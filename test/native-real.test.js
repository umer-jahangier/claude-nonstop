'use strict';

// Installing, updating and removing with the real programs, in a folder of its own. It runs when
// it's told where they are, as CI does after building them:
//
//   CLAUDE_NONSTOP_BUILT=native/target/release node --test test/native-real.test.js
//
// It starts the real notch for a few seconds, so it needs a desktop.

const { test, after } = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('crypto');
const fs = require('fs');
const http = require('http');
const path = require('path');
const { spawn, spawnSync } = require('child_process');
const { isolate, BIN } = require('./helpers');

const built = process.env.CLAUDE_NONSTOP_BUILT && path.resolve(process.env.CLAUDE_NONSTOP_BUILT);
// Rust finds its own things in the real home folder, which is about to be another one.
for (const [name, dir] of [['CARGO_HOME', '.cargo'], ['RUSTUP_HOME', '.rustup']]) process.env[name] = process.env[name] || path.join(require('os').homedir(), dir);
const { root, env } = isolate();
const home = env.CLAUDE_NONSTOP_HOME;
delete process.env.CLAUDE_NONSTOP_NO_NATIVE;
// The Start menu and the applications of this computer's real user are left alone.
process.env.APPDATA = path.join(root, 'roaming');
process.env.XDG_DATA_HOME = path.join(root, 'share');
const key = crypto.generateKeyPairSync('ed25519');
process.env.CLAUDE_NONSTOP_TEST_RELEASE_KEY = key.publicKey.export({ type: 'spki', format: 'pem' });

const native = require('../src/native');
const pkg = require('../package.json');
const { readJson } = require('../src/files');

const WIN = process.platform === 'win32';
const wait = async (what, done, seconds = 20) => {
  for (let i = 0; i < seconds * 10; i++) {
    if (await done()) return;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  assert.fail(`waited too long for ${what}`);
};
// The process numbers of our notch: the ones started from this test's own folder.
function notches() {
  const r = WIN
    ? spawnSync('powershell', ['-NoProfile', '-Command', `Get-CimInstance Win32_Process -Filter "Name='claude-nonstop-notch.exe'" | Where-Object { $_.CommandLine -like '*${path.basename(root)}*' } | ForEach-Object { $_.ProcessId }`], { encoding: 'utf8' })
    : spawnSync('pgrep', ['-f', `${path.basename(root)}.*claude-nonstop-notch`], { encoding: 'utf8' });
  return r.stdout.split(/\s+/).filter(Boolean).map(Number);
}

const files = {};
const server = http.createServer((req, res) => {
  const body = files[req.url.slice(1)];
  if (!body) return res.writeHead(404).end();
  res.writeHead(200).end(body);
});
let gateway = null;
after(() => {
  server.close();
  if (gateway) gateway.kill();
  for (const pid of notches()) process.kill(pid);
});

test('installed, started with the gateway, replaced while it runs, and removed without a trace', { skip: built ? false : 'say where the built programs are with CLAUDE_NONSTOP_BUILT', timeout: 240000 }, async () => {
  const archive = require('../scripts/pack-native').pack(built, path.join(root, 'out'));
  const name = path.basename(archive);
  files[name] = fs.readFileSync(archive);
  files[`${name}.sig`] = crypto.sign(null, Buffer.from(native.signedText(pkg.version, native.target(), crypto.createHash('sha256').update(files[name]).digest('hex'))), key.privateKey).toString('base64');
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  process.env.CLAUDE_NONSTOP_NATIVE_URL = `http://127.0.0.1:${server.address().port}`;

  // What setup does. The notch waits for the gateway.
  assert.deepEqual(await native.ensure(), { ok: true, changed: true, left: [] });
  assert.ok(native.program('notch') && native.program('app'));
  if (WIN) assert.ok(fs.existsSync(path.join(process.env.APPDATA, 'Microsoft', 'Windows', 'Start Menu', 'Programs', 'claude-nonstop.lnk')), 'in the Start menu');
  await wait('the notch', () => notches().length === 1);
  const [first] = notches();
  assert.equal(spawnSync(native.program('notch'), ['--quit']).status, 0);
  await wait('it to end', () => notches().length === 0);

  // It comes with the gateway, and finds it.
  require('../src/config').update((c) => (c.port = 20000 + (process.pid % 20000)));
  gateway = spawn(process.execPath, [BIN, 'serve'], { env: { ...process.env, CLAUDE_NONSTOP_NO_PORT80: '1', CLAUDE_NONSTOP_NATIVE_DELAY_MS: '3600000', CLAUDE_NONSTOP_UPDATE_DELAY_MS: '3600000' }, stdio: 'ignore' });
  await wait('the gateway to start the notch', () => notches().length === 1, 30);
  const [second] = notches();
  assert.notEqual(second, first);

  // An older one is replaced while it runs.
  fs.writeFileSync(path.join(native.ROOT, 'version'), '1.0.0\n');
  assert.equal((await native.ensure()).changed, true);
  await wait('the new notch in place of the old one', () => {
    const now = notches();
    return now.length === 1 && now[0] !== second;
  });
  assert.equal(native.installedVersion(), pkg.version);
  assert.ok(fs.readdirSync(native.ROOT).filter((n) => n.startsWith('.')).length <= Object.keys(native.NAMES).length + 3);

  // Both switched off: no process is left. On again: it's back.
  const config = require('../src/config');
  config.update((c) => (c.notch.on = false));
  await wait('it to end when switched off', () => notches().length === 0);
  config.update((c) => (c.widget.on = true));
  await wait('it to start for the widget', () => notches().length === 1);

  gateway.kill();
  gateway = null;
  assert.equal(await native.remove(), true);
  await wait('the notch to end', () => notches().length === 0);
  for (const f of ['native', 'notch.json', 'notch.log', 'app-data', 'app.log', 'app-window.json']) assert.equal(fs.existsSync(path.join(home, f)), false, f);
  if (WIN) assert.equal(fs.existsSync(path.join(process.env.APPDATA, 'Microsoft', 'Windows', 'Start Menu', 'Programs', 'claude-nonstop.lnk')), false);
  assert.equal(readJson(path.join(home, 'notch.json'), null), null);
});
