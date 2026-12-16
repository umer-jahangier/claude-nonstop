// ag-bridge: the transport half of claude-nonstop's Antigravity bridge.
//
// claude-nonstop (Node) builds a Code Assist request that is byte-for-byte Antigravity's — the
// envelope, the tool parameters, the User-Agent, the headers. What Node cannot reproduce is the way
// the bytes leave the machine: Node's TLS ClientHello is its own, not the Go client's that
// Antigravity (agy) uses, and that fingerprint is visible to Google. This helper carries the request
// instead. It replays agy's exact ClientHello with uTLS — captured once into clienthello.b64 and
// rebuilt here with fresh ephemeral keys per connection — and speaks the same HTTP (agy negotiates
// HTTP/1.1; its ALPN offers only http/1.1) over Go's net/http, so the TLS and HTTP fingerprints are
// the genuine client's, not Node's.
//
// One deviation from agy's exact bytes: agy's key_share offers X25519MLKEM768 + P-384, but uTLS
// cannot complete a handshake with a P-384 ECDHE share, so the second share is X25519. Key_share
// groups are not part of JA3 or JA4 (which cover the supported_groups list, kept identical) and the
// keys are random per connection, so JA3/JA4 and the rest of the ClientHello stay identical to agy.
//
// It is a pure transport: it adds nothing to the request and makes no decisions. Node writes one
// JSON descriptor to stdin; the helper writes one JSON status line to stdout followed by the raw
// (already decompressed) response body, and exits. Any failure is a single JSON {"error":...} line.
package main

import (
	"bufio"
	"bytes"
	"compress/gzip"
	"context"
	_ "embed"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"os"
	"time"

	utls "github.com/refraction-networking/utls"
)

//go:embed clienthello.b64
var clientHelloB64 string

type descriptor struct {
	URL         string     `json:"url"`
	Method      string     `json:"method"`
	Headers     [][]string `json:"headers"`
	BodyB64     string     `json:"bodyB64"`
	GzipRequest bool       `json:"gzipRequest"`
	TimeoutMs   int        `json:"timeoutMs"`
}

// buildSpec rebuilds agy's ClientHello spec from the embedded capture. Two fixes to the key_share
// let uTLS actually complete a handshake: it rebuilds the shares (so uTLS generates and stores fresh
// private keys) and uses X25519 as the classical share in place of agy's P-384, which uTLS can't
// drive. Everything else — ciphers, extension list and order, supported_groups — is agy's verbatim.
func buildSpec() (*utls.ClientHelloSpec, error) {
	raw, err := base64.StdEncoding.DecodeString(clientHelloB64)
	if err != nil {
		return nil, err
	}
	fp := &utls.Fingerprinter{AllowBluntMimicry: true}
	spec, err := fp.FingerprintClientHello(raw)
	if err != nil {
		return nil, err
	}
	for _, ext := range spec.Extensions {
		if ks, ok := ext.(*utls.KeyShareExtension); ok {
			ks.KeyShares = []utls.KeyShare{{Group: utls.X25519MLKEM768}, {Group: utls.X25519}}
		}
	}
	return spec, nil
}

// dialTLS dials host:443 and replays agy's ClientHello over the connection.
func dialTLS(ctx context.Context, host string, spec *utls.ClientHelloSpec) (*utls.UConn, error) {
	tcp, err := (&net.Dialer{Timeout: 30 * time.Second}).DialContext(ctx, "tcp", net.JoinHostPort(host, "443"))
	if err != nil {
		return nil, err
	}
	uconn := utls.UClient(tcp, &utls.Config{ServerName: host}, utls.HelloCustom)
	if err := uconn.ApplyPreset(spec); err != nil {
		tcp.Close()
		return nil, err
	}
	if err := uconn.HandshakeContext(ctx); err != nil {
		tcp.Close()
		return nil, err
	}
	return uconn, nil
}

func fail(err string) {
	out := bufio.NewWriter(os.Stdout)
	enc := json.NewEncoder(out)
	_ = enc.Encode(map[string]string{"error": err})
	_ = out.Flush()
	os.Exit(1)
}

func main() {
	// --selftest: prove the embedded ClientHello loads and parses, no network.
	if len(os.Args) > 1 && os.Args[1] == "--selftest" {
		if _, err := buildSpec(); err != nil {
			fmt.Fprintln(os.Stderr, "selftest:", err)
			os.Exit(1)
		}
		fmt.Println("ok")
		os.Exit(0)
	}
	// --probe <host>: TLS handshake only (no HTTP, no auth, nothing account-related); reports ALPN.
	if len(os.Args) > 2 && os.Args[1] == "--probe" {
		spec, err := buildSpec()
		if err != nil {
			fmt.Fprintln(os.Stderr, "probe spec:", err)
			os.Exit(1)
		}
		ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
		defer cancel()
		uconn, err := dialTLS(ctx, os.Args[2], spec)
		if err != nil {
			fmt.Fprintln(os.Stderr, "probe:", err)
			os.Exit(1)
		}
		st := uconn.ConnectionState()
		fmt.Printf("handshake ok: version=%x cipher=%x alpn=%q\n", st.Version, st.CipherSuite, st.NegotiatedProtocol)
		uconn.Close()
		os.Exit(0)
	}

	in, err := io.ReadAll(os.Stdin)
	if err != nil {
		fail("read stdin: " + err.Error())
	}
	var d descriptor
	if err := json.Unmarshal(in, &d); err != nil {
		fail("bad descriptor: " + err.Error())
	}
	if d.TimeoutMs <= 0 {
		d.TimeoutMs = 600000
	}

	spec, err := buildSpec()
	if err != nil {
		fail("build clienthello spec: " + err.Error())
	}
	u, err := url.Parse(d.URL)
	if err != nil {
		fail("bad url: " + err.Error())
	}
	host := u.Hostname()

	ctx, cancel := context.WithTimeout(context.Background(), time.Duration(d.TimeoutMs)*time.Millisecond)
	defer cancel()

	// One connection, carrying agy's ClientHello, handed to Go's HTTP/1.1 transport. Go adds
	// Accept-Encoding: gzip and transparently decompresses the response, exactly as agy's Go client
	// does, so what we stream on is already-decoded SSE.
	var dialed *utls.UConn
	tr := &http.Transport{
		DialTLSContext: func(ctx context.Context, network, addr string) (net.Conn, error) {
			c, err := dialTLS(ctx, host, spec)
			if err != nil {
				return nil, err
			}
			dialed = c
			return c, nil
		},
		ForceAttemptHTTP2:     false,
		MaxIdleConns:          1,
		ResponseHeaderTimeout: time.Duration(d.TimeoutMs) * time.Millisecond,
	}
	defer func() {
		if dialed != nil {
			dialed.Close()
		}
	}()

	body, err := base64.StdEncoding.DecodeString(d.BodyB64)
	if err != nil {
		fail("decode body: " + err.Error())
	}
	if d.GzipRequest && len(body) > 0 {
		var buf bytes.Buffer
		gz := gzip.NewWriter(&buf)
		_, _ = gz.Write(body)
		_ = gz.Close()
		body = buf.Bytes()
	}

	method := d.Method
	if method == "" {
		method = "POST"
	}
	req, err := http.NewRequestWithContext(ctx, method, d.URL, bytes.NewReader(body))
	if err != nil {
		fail("new request: " + err.Error())
	}
	req.ContentLength = int64(len(body))
	for _, kv := range d.Headers {
		if len(kv) != 2 {
			continue
		}
		req.Header.Set(kv[0], kv[1])
	}
	if d.GzipRequest && len(body) > 0 {
		req.Header.Set("content-encoding", "gzip")
	}

	resp, err := tr.RoundTrip(req)
	if err != nil {
		fail("roundtrip: " + err.Error())
	}
	defer resp.Body.Close()

	// Status line, then the body streamed straight to stdout (unbuffered) so SSE events reach Node
	// as they arrive rather than all at once at the end.
	hdrs := make([][]string, 0, len(resp.Header))
	for k, vs := range resp.Header {
		for _, v := range vs {
			hdrs = append(hdrs, []string{k, v})
		}
	}
	status := map[string]interface{}{"status": resp.StatusCode, "headers": hdrs}
	line, _ := json.Marshal(status)
	os.Stdout.Write(append(line, '\n'))
	buf := make([]byte, 32*1024)
	for {
		n, rerr := resp.Body.Read(buf)
		if n > 0 {
			if _, werr := os.Stdout.Write(buf[:n]); werr != nil {
				os.Exit(1)
			}
		}
		if rerr == io.EOF {
			break
		}
		if rerr != nil {
			os.Exit(1)
		}
	}
}
