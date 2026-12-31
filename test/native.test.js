'use strict';

// The notch and the app window: fetched, checked, put in place, replaced and removed. The programs
// here are small stand-ins; the real ones are tested in native/.

const { test, after } = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('crypto');
const fs = require('fs');
const http = require('http');
const path = require('path');
const { spawnSync } = require('child_process');
const { isolate } = require('./helpers');

const { root, env } = isolate();
delete process.env.CLAUDE_NONSTOP_NO_NATIVE;
const key = crypto.generateKeyPairSync('ed25519');
process.env.CLAUDE_NONSTOP_TEST_RELEASE_KEY = key.publicKey.export({ type: 'spki', format: 'pem' });

process.env.XDG_CONFIG_HOME = path.join(root, 'config');
process.env.XDG_DATA_HOME = path.join(root, 'share');

const native = require('../src/native');
const config = require('../src/config');
const pkg = require('../package.json');

const WIN = process.platform === 'win32';
const said = path.join(root, 'said.txt');
const target = native.target();
const mine = { skip: target ? false : 'no native programs for this kind of computer' };

// A program that writes down how it was called. On Windows it has to be a real .exe: Node's own,
// which says its version its own way, so there the check of `--version` is told apart below.
const script = (name, version, starts = true) => `#!/bin/sh\necho "${name} ${version} $*" >> "${said}"\n${starts ? `[ "$1" = --version ] && echo "claude-nonstop-${name} ${version}"\nexit 0` : 'exit 1'}\n`;

let release = {};
const server = http.createServer((req, res) => {
  const body = release[decodeURIComponent(req.url.slice(1))];
  if (body === undefined) return res.writeHead(404).end();
  res.writeHead(200).end(body);
});
const listening = new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
after(() => server.close());

// An archive with both programs, signed.
function pack(version, { signer = key.privateKey, signedAs = [version, target], broken = [], leaveOut = [] } = {}) {
  const dir = fs.mkdtempSync(path.join(root, 'pack-'));
  for (const [name, file] of Object.entries(native.NAMES)) {
    if (leaveOut.includes(name)) continue;
    const place = file.endsWith('.app') ? path.join(dir, file, 'Contents', 'MacOS', 'claude-nonstop-app') : path.join(dir, file);
    fs.mkdirSync(path.dirname(place), { recursive: true });
    fs.writeFileSync(place, script(name, version, !broken.includes(name)), { mode: 0o755 });
  }
  const archive = path.join(root, `${path.basename(dir)}.tar.gz`);
  const r = spawnSync('tar', ['-czf', `../${path.basename(archive)}`, '.'], { cwd: dir });
  assert.equal(r.status, 0, String(r.stderr));
  const bytes = fs.readFileSync(archive);
  const sha = crypto.createHash('sha256').update(bytes).digest('hex');
  const name = native.archiveName(pkg.version, target);
  release = { [name]: bytes, [`${name}.sig`]: crypto.sign(null, Buffer.from(native.signedText(...signedAs, sha)), signer).toString('base64') };
}

async function ready() {
  await listening;
  process.env.CLAUDE_NONSTOP_NATIVE_URL = `http://127.0.0.1:${server.address().port}`;
}
const calls = () => (fs.existsSync(said) ? fs.readFileSync(said, 'utf8').trim().split('\n') : []);
const waitFor = async (what, done) => {
  for (let i = 0; i < 100; i++) {
    if (done()) return;
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  assert.fail(`waited too long for ${what}`);
};

test('every kind of computer gets its own archive, and one signature stands for nothing else', () => {
  assert.equal(native.target('win32', 'x64'), 'win32-x64');
  assert.equal(native.target('win32', 'arm64'), 'win32-arm64');
  assert.equal(native.target('darwin', 'arm64'), 'darwin-universal');
  assert.equal(native.target('linux', 'riscv64'), null);
  assert.equal(native.target('freebsd', 'x64'), null);
  const texts = new Set([native.signedText('1.0.0', 'win32-x64', 'aa'), native.signedText('1.0.0', 'win32-arm64', 'aa'), native.signedText('1.0.1', 'win32-x64', 'aa'), require('../src/update').signedText('1.0.0', 'aa')]);
  assert.equal(texts.size, 4);
});

test('a copy that runs from its source folder downloads nothing', async () => {
  const r = await native.ensure();
  assert.equal(r.ok, false);
  assert.match(r.why, /source folder/);
  assert.equal(fs.existsSync(native.ROOT), false);
});

test('without a download for this version everything else goes on, and the reason is in plain words', mine, async () => {
  await ready();
  release = {};
  const r = await native.ensure();
  assert.equal(r.ok, false);
  assert.match(r.why, /has no notch and app window for this computer\. The page opens in your browser instead\./);
  process.env.CLAUDE_NONSTOP_NATIVE_URL = 'http://127.0.0.1:1';
  const offline = await native.ensure();
  assert.match(offline.why, /Couldn't download the notch and app window\..*tries again by itself\./);
  assert.doesNotMatch(`${r.why}${offline.why}`, /HTTP|ECONN|404/);
  assert.deepEqual(native.status(), { notch: false, app: false, available: true, installing: false, why: offline.why });
});

test('a download that is not signed, or signed for something else, is never unpacked or run', mine, async () => {
  await ready();
  const stranger = crypto.generateKeyPairSync('ed25519').privateKey;
  for (const how of [{ signer: stranger }, { signedAs: ['0.0.1', target] }, { signedAs: [pkg.version, 'win32-x86'] }]) {
    pack(pkg.version, how);
    const r = await native.ensure();
    assert.equal(r.ok, false);
    assert.match(r.why, /didn't pass its safety check/);
    assert.equal(native.program('notch'), null);
  }
  pack(pkg.version);
  release[`${native.archiveName(pkg.version, target)}`] = Buffer.concat([release[native.archiveName(pkg.version, target)], Buffer.from('x')]);
  assert.match((await native.ensure()).why, /safety check/);
  assert.deepEqual(calls(), [], 'nothing of it ran');
  assert.deepEqual(fs.readdirSync(native.ROOT), [], 'nothing of it stays');
});

// The rest starts the stand-ins, which are shell scripts.
const scripts = { skip: WIN ? 'on Windows this runs with the real programs (native/app/tests, test/native-real.test.js)' : mine.skip };

test('installs both, starts the notch if it is on, and does nothing the second time', scripts, async () => {
  await ready();
  if (process.platform === 'linux') process.env.DISPLAY = process.env.DISPLAY || ':0';
  pack(pkg.version);
  const [a, b] = await Promise.all([native.ensure(), native.ensure()]);
  assert.deepEqual([a.ok, a.changed, b], [true, true, a], 'two at once are one');
  assert.equal(native.installedVersion(), pkg.version);
  assert.deepEqual(native.status(), { notch: true, app: true, available: true, installing: false, why: null });
  await waitFor('the notch', () => calls().includes(`notch ${pkg.version} --replace`));
  release = {};
  assert.deepEqual(await native.ensure(), { ok: true, changed: false });
  assert.deepEqual(fs.readdirSync(native.ROOT).sort(), [...Object.values(native.NAMES), 'version'].sort());
  if (process.platform === 'linux') {
    const start = fs.readFileSync(path.join(process.env.XDG_CONFIG_HOME, 'autostart', 'claude-nonstop-notch.desktop'), 'utf8');
    assert.ok(start.includes(`Exec="${native.program('notch')}"`), 'starts with the desktop');
    assert.ok(fs.existsSync(path.join(process.env.XDG_DATA_HOME, 'applications', 'claude-nonstop.desktop')));
  }
});

test('an update replaces them, and a broken one leaves the old ones as they were', scripts, async () => {
  await ready();
  fs.writeFileSync(path.join(native.ROOT, 'version'), '1.0.0\n');
  fs.writeFileSync(said, '');
  pack('9.9.9', { signedAs: [pkg.version, target], leaveOut: ['app'] });
  let r = await native.ensure();
  assert.equal(r.ok, false);
  assert.match(r.why, /The version you had keeps working\./);
  assert.match(fs.readFileSync(native.program('notch'), 'utf8'), new RegExp(`notch ${pkg.version.replace(/\./g, '\\.')}`));
  pack('9.9.9', { signedAs: [pkg.version, target], broken: ['notch', 'app'] });
  r = await native.ensure();
  assert.match(r.why, /don't start on this computer\. The version you had keeps working/);
  assert.equal(native.installedVersion(), '1.0.0', 'so it is tried again');
  config.update((c) => (c.notch.on = false));
  pack('9.9.9', { signedAs: [pkg.version, target], broken: ['app'] });
  r = await native.ensure();
  assert.deepEqual([r.ok, r.left], [true, ['app']], 'the one that starts is used');
  assert.match(fs.readFileSync(native.program('notch'), 'utf8'), /9\.9\.9/);
  assert.ok(!calls().some((c) => c.includes('--replace')), 'switched off, it is not started');
  config.update((c) => (c.notch.on = true));
});

test('the notch starts when it is switched on, not at every change of a setting', scripts, async () => {
  fs.writeFileSync(said, '');
  native.follow({ notch: { on: false }, widget: { on: false } });
  native.follow({ notch: { on: false }, widget: { on: true } });
  native.follow({ notch: { on: true }, widget: { on: true } });
  await waitFor('the notch', () => calls().length === 1);
  await new Promise((resolve) => setTimeout(resolve, 200));
  assert.equal(calls().length, 1);
});

test('removing closes both and leaves nothing behind', mine, async () => {
  fs.mkdirSync(path.join(env.CLAUDE_NONSTOP_HOME, 'app-data', 'x'), { recursive: true });
  for (const f of ['notch.log', 'app.log', 'app-window.json']) fs.writeFileSync(path.join(env.CLAUDE_NONSTOP_HOME, f), 'x');
  fs.writeFileSync(said, '');
  const had = await native.remove();
  assert.equal(had, !WIN);
  if (!WIN) assert.ok(calls().includes(`notch 9.9.9 --quit`) && calls().some((c) => /^app .* --quit$/.test(c)));
  for (const f of ['native', 'app-data', 'notch.log', 'app.log', 'app-window.json']) assert.equal(fs.existsSync(path.join(env.CLAUDE_NONSTOP_HOME, f)), false, f);
  if (process.platform === 'linux') assert.equal(fs.existsSync(path.join(process.env.XDG_CONFIG_HOME, 'autostart', 'claude-nonstop-notch.desktop')), false);
  assert.equal(await native.remove(), false, 'twice is fine');
});

test('a folder with a build of your own is used as it is', async () => {
  const dir = path.join(root, 'my build');
  fs.mkdirSync(dir);
  fs.writeFileSync(path.join(dir, native.NAMES.notch), script('notch', '0'), { mode: 0o755 });
  process.env.CLAUDE_NONSTOP_NATIVE = dir;
  try {
    assert.equal(native.program('notch'), path.join(dir, native.NAMES.notch));
    assert.equal(native.program('app'), null);
    assert.deepEqual(await native.ensure(), { ok: true, changed: false });
  } finally {
    delete process.env.CLAUDE_NONSTOP_NATIVE;
  }
});
