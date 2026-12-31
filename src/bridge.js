'use strict';

// The Antigravity transport bridge (see bridge/bridge.go). A Google account's request to Code
// Assist is built here in Node to be byte-for-byte Antigravity's, but Node's own TLS ClientHello
// and HTTP/2 framing are not the Go client's that Antigravity (agy) uses, and that fingerprint is
// visible to Google. This module hands the finished request to the Go helper, which replays agy's
// exact ClientHello (uTLS) over Go's HTTP/2 — so the bytes on the wire are the genuine client's.
//
// It is used only for the Google-account (token) path, and only when the helper is present or can
// be built; otherwise the gateway falls back to its ordinary Node transport (fingerprint aside, the
// request itself is unchanged). Set CLAUDE_NONSTOP_BRIDGE=0 to force the Node transport.

const fs = require('fs');
const path = require('path');
const { spawn, execFileSync } = require('child_process');
const { PassThrough } = require('stream');
const paths = require('./paths');
const { log } = require('./files');

const EXE = process.platform === 'win32' ? '.exe' : '';
const SRC_DIR = path.resolve(__dirname, '..', 'bridge');
const PACKAGED = path.join(SRC_DIR, `ag-bridge${EXE}`);
const CACHED = path.join(paths.HOME, 'bridge', `ag-bridge${EXE}`);

const enabled = () => process.env.CLAUDE_NONSTOP_BRIDGE !== '0';

// A usable binary path, or null. Prefers an explicit override, then a binary shipped next to the
// source, then one built earlier into the cache, then a one-time build from source if `go` is on
// PATH. The outcome (path or null) is worked out once per process.
let resolved; // undefined = not tried; null = none; string = path
function binary() {
  if (resolved !== undefined) return resolved;
  resolved = null;
  const candidates = [process.env.CLAUDE_NONSTOP_BRIDGE_BIN, PACKAGED, CACHED].filter(Boolean);
  for (const p of candidates) {
    if (usable(p)) { resolved = p; return resolved; }
  }
  const built = build();
  if (built && usable(built)) resolved = built;
  return resolved;
}

// How a helper is started: as a program, or with Node when it's a script (the tests' stand-in,
// which Windows can't start by itself).
const startWith = (p, args = []) => (/\.js$/i.test(p) ? [process.execPath, [p, ...args]] : [p, args]);

function usable(p) {
  try {
    fs.accessSync(p, fs.constants.X_OK);
    const out = execFileSync(...startWith(p, ['--selftest']), { timeout: 10000, windowsHide: true }).toString().trim();
    return out === 'ok';
  } catch { return false; }
}

// Builds the helper from the committed Go source into the cache dir. Needs `go` on PATH and (once)
// network for the modules; a failure just leaves the gateway on its Node transport.
let buildTried = false;
function build() {
  if (buildTried) return null;
  buildTried = true;
  try {
    execFileSync('go', ['version'], { timeout: 10000 });
  } catch { return null; }
  try {
    fs.mkdirSync(path.dirname(CACHED), { recursive: true });
    log('bridge: building the Antigravity transport helper (one time)…');
    execFileSync('go', ['build', '-o', CACHED, '.'], { cwd: SRC_DIR, timeout: 180000, stdio: 'ignore' });
    log('bridge: helper built.');
    return CACHED;
  } catch (e) {
    log(`bridge: couldn't build the helper (${e.message.split('\n')[0]}); using the Node transport`);
    return null;
  }
}

// True when the bridge can carry traffic (enabled and a working helper is available).
const ready = () => enabled() && !!binary();

// Sends one request through the helper. Same shape as gateway.forward: resolves { res, upstream }
// where res is a Readable with .statusCode/.headers, or { error }. Headers whose values the Go
// client owns (content-length, accept-encoding) are dropped so it sets them the way agy does.
function forward(url, method, body, headers, { gzipRequest = false, timeoutMs } = {}) {
  return new Promise((resolve) => {
    const bin = binary();
    if (!bin) { resolve({ error: new Error('bridge helper unavailable') }); return; }
    let settled = false;
    const finish = (v) => { if (!settled) { settled = true; resolve(v); } };

    const hdrs = Object.entries(headers || {})
      .filter(([k]) => !['content-length', 'accept-encoding'].includes(k.toLowerCase()))
      .map(([k, v]) => [k, String(v)]);
    const descriptor = {
      url, method: method || 'POST', headers: hdrs,
      bodyB64: Buffer.from(body && body.length ? body : '').toString('base64'),
      gzipRequest: !!gzipRequest, timeoutMs: timeoutMs || 600000,
    };

    let child;
    try { child = spawn(...startWith(bin), { stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true }); }
    catch (e) { finish({ error: e }); return; }

    let errBuf = '';
    child.stderr.on('data', (d) => { errBuf += d; });
    child.on('error', (e) => finish({ error: e }));

    const out = new PassThrough();
    // Whoever reads the reply hears about its errors too; one nobody reads must not end the gateway.
    out.on('error', () => {});
    child.stdin.on('error', () => {});
    const upstream = { destroy: () => { try { child.kill(); } catch { /* already gone */ } } };
    let headerDone = false;
    let buf = Buffer.alloc(0);
    child.stdout.on('data', (chunk) => {
      if (headerDone) { out.write(chunk); return; }
      buf = Buffer.concat([buf, chunk]);
      const nl = buf.indexOf(0x0a);
      if (nl === -1) return;
      const line = buf.slice(0, nl).toString('utf8');
      const rest = buf.slice(nl + 1);
      headerDone = true;
      let status;
      try { status = JSON.parse(line); }
      catch { child.kill(); finish({ error: new Error('bridge: unreadable status line') }); return; }
      if (status.error) { finish({ error: new Error(`bridge: ${status.error}`) }); return; }
      out.statusCode = status.status;
      out.headers = {};
      for (const [k, v] of status.headers || []) out.headers[String(k).toLowerCase()] = v;
      finish({ res: out, upstream });
      if (rest.length) out.write(rest);
    });
    child.on('close', (code) => {
      // The helper ends well only when the reply did: anything else is a reply cut off.
      if (headerDone && code === 0) out.end();
      else if (headerDone) out.destroy(Object.assign(new Error('the connection was lost partway through the reply'), { code: 'ECONNRESET' }));
      else finish({ error: new Error(`bridge exited (${code})${errBuf ? ': ' + errBuf.trim().slice(0, 300) : ''}`) });
    });

    try { child.stdin.write(JSON.stringify(descriptor)); child.stdin.end(); }
    catch (e) { finish({ error: e }); }
  });
}

module.exports = { enabled, ready, forward, binary };
