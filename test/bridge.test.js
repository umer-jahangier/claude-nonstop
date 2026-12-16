'use strict';

// The Antigravity transport bridge's Node side (src/bridge.js): it hands a finished request to the
// Go helper and turns the helper's stdout back into a response stream. These tests drive it with a
// fake helper that speaks the same stdio protocol, so the Node integration — descriptor shape,
// header stripping, status parsing, incremental streaming, errors and the on/off switch — is
// checked without a real TLS handshake (the real helper's fingerprint parity is verified separately).

const { test } = require('node:test');
const assert = require('node:assert');
const fs = require('fs');
const os = require('os');
const path = require('path');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ag-bridge-test-'));

// A fake helper: `--selftest` prints ok; otherwise it reads the descriptor and acts on FAKE_MODE.
// In echo mode it writes the descriptor it received to $FAKE_ECHO so the test can inspect it.
function fakeHelper() {
  const p = path.join(dir, 'fake-helper.js');
  fs.writeFileSync(p, `#!/usr/bin/env node
const fs = require('fs');
if (process.argv.includes('--selftest')) { process.stdout.write('ok'); process.exit(0); }
let input = '';
process.stdin.on('data', (d) => { input += d; });
process.stdin.on('end', () => {
  const mode = process.env.FAKE_MODE || 'ok';
  if (process.env.FAKE_ECHO) fs.writeFileSync(process.env.FAKE_ECHO, input);
  if (mode === 'error') { process.stdout.write(JSON.stringify({ error: 'boom' }) + '\\n'); process.exit(1); }
  if (mode === 'crash') { process.exit(3); }
  process.stdout.write(JSON.stringify({ status: 200, headers: [['content-type', 'text/event-stream']] }) + '\\n');
  process.stdout.write('data: one\\n\\n');
  setTimeout(() => { process.stdout.write('data: two\\n\\n'); process.exit(0); }, 10);
});
`);
  fs.chmodSync(p, 0o755);
  return p;
}

// Fresh module with the given env, so binary() re-resolves against the fake each time.
function freshBridge(env) {
  for (const k of Object.keys(env)) process.env[k] = env[k];
  delete require.cache[require.resolve('../src/bridge')];
  return require('../src/bridge');
}

function readAll(stream) {
  return new Promise((resolve, reject) => {
    let buf = '';
    stream.on('data', (d) => { buf += d; });
    stream.on('end', () => resolve(buf));
    stream.on('error', reject);
  });
}

test('the bridge streams the helper\'s answer back as a response', async () => {
  const bin = fakeHelper();
  const bridge = freshBridge({ CLAUDE_NONSTOP_BRIDGE_BIN: bin, CLAUDE_NONSTOP_BRIDGE: '1', FAKE_MODE: 'ok', FAKE_ECHO: '' });
  assert.equal(bridge.ready(), true);
  const r = await bridge.forward('https://cloudcode-pa.googleapis.com/x:streamGenerateContent?alt=sse', 'POST', Buffer.from('{"a":1}'), { authorization: 'Bearer t', 'content-type': 'application/json' });
  assert.ok(!r.error, r.error && r.error.message);
  assert.equal(r.res.statusCode, 200);
  assert.equal(r.res.headers['content-type'], 'text/event-stream');
  const body = await readAll(r.res);
  assert.match(body, /data: one/);
  assert.match(body, /data: two/);
});

test('the descriptor carries the body and drops the headers the Go client owns', async () => {
  const bin = fakeHelper();
  const echo = path.join(dir, 'echo.json');
  const bridge = freshBridge({ CLAUDE_NONSTOP_BRIDGE_BIN: bin, CLAUDE_NONSTOP_BRIDGE: '1', FAKE_MODE: 'ok', FAKE_ECHO: echo });
  const r = await bridge.forward('https://x/y', 'POST', Buffer.from('{"hello":"world"}'),
    { authorization: 'Bearer t', 'user-agent': 'antigravity/cli/1.5.32', 'content-type': 'application/json', 'content-length': '17', 'accept-encoding': 'identity' });
  await readAll(r.res);
  const d = JSON.parse(fs.readFileSync(echo, 'utf8'));
  const keys = d.headers.map(([k]) => k.toLowerCase());
  assert.ok(keys.includes('authorization'));
  assert.ok(keys.includes('user-agent'));
  assert.ok(keys.includes('content-type'));
  assert.ok(!keys.includes('content-length'), 'content-length is set by the Go client');
  assert.ok(!keys.includes('accept-encoding'), 'accept-encoding is added by the Go client');
  assert.equal(Buffer.from(d.bodyB64, 'base64').toString('utf8'), '{"hello":"world"}');
  assert.equal(d.gzipRequest, false);
});

test('a helper error becomes a forward error, not a bad response', async () => {
  const bin = fakeHelper();
  const bridge = freshBridge({ CLAUDE_NONSTOP_BRIDGE_BIN: bin, CLAUDE_NONSTOP_BRIDGE: '1', FAKE_MODE: 'error', FAKE_ECHO: '' });
  const r = await bridge.forward('https://x/y', 'POST', Buffer.from('{}'), { 'content-type': 'application/json' });
  assert.ok(r.error);
  assert.match(r.error.message, /boom/);
});

test('a helper that dies before answering is reported, not left hanging', async () => {
  const bin = fakeHelper();
  const bridge = freshBridge({ CLAUDE_NONSTOP_BRIDGE_BIN: bin, CLAUDE_NONSTOP_BRIDGE: '1', FAKE_MODE: 'crash', FAKE_ECHO: '' });
  const r = await bridge.forward('https://x/y', 'POST', Buffer.from('{}'), {});
  assert.ok(r.error);
  assert.match(r.error.message, /exited/);
});

test('CLAUDE_NONSTOP_BRIDGE=0 turns the bridge off', () => {
  const bin = fakeHelper();
  const bridge = freshBridge({ CLAUDE_NONSTOP_BRIDGE_BIN: bin, CLAUDE_NONSTOP_BRIDGE: '0' });
  assert.equal(bridge.enabled(), false);
  assert.equal(bridge.ready(), false);
});
