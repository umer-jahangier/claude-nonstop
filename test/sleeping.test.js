'use strict';

// The sleeping gateway with the real notch program in front of it. It runs when it's told where
// the built programs are, as CI does:
//
//   CLAUDE_NONSTOP_BUILT=native/target/release node --test test/sleeping.test.js

const { test, before, after } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const path = require('path');
const { spawn } = require('child_process');
const { isolate, startFakeApi, testKey, call, BIN } = require('./helpers');

const built = process.env.CLAUDE_NONSTOP_BUILT && path.resolve(process.env.CLAUDE_NONSTOP_BUILT);
const skip = built ? false : 'say where the built programs are with CLAUDE_NONSTOP_BUILT';
const { env } = isolate();
const home = env.CLAUDE_NONSTOP_HOME;
if (process.platform === 'win32') process.env.CLAUDE_NONSTOP_KEYSTORE = 'dpapi';
delete process.env.CLAUDE_NONSTOP_NO_NATIVE;
Object.assign(process.env, { CLAUDE_NONSTOP_NATIVE: built || '', CLAUDE_NONSTOP_NO_PORT80: '1', CLAUDE_NONSTOP_QUIET_MS: '1200' });

const config = require('../src/config');
const vault = require('../src/vault');
const keys = require('../src/keys');
const { readJson } = require('../src/files');

const PORT = 21000 + (process.pid % 20000);
const base = `http://127.0.0.1:${PORT}`;
const nap = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const wait = async (what, done, seconds = 25) => {
  for (let i = 0; i < seconds * 20; i++) {
    if (await done()) return;
    await nap(50);
  }
  assert.fail(`waited too long for ${what}\n${log().split('\n').slice(-15).join('\n')}`);
};
const log = () => ['claude-nonstop.log', 'notch.log', 'gateway.log'].map((f) => { try { return fs.readFileSync(path.join(home, f), 'utf8'); } catch { return ''; } }).join('\n');
const pid = () => (readJson(path.join(home, 'server.json'), null) || {}).pid || null;
const alive = (p) => { try { process.kill(p, 0); return true; } catch { return false; } };
const asleep = async () => { let last; await wait('it to sleep', () => { last = pid() || last; return !pid() && !(last && alive(last)); }); };
const pids = new Set();

// How many notch programs run out of the folder with the built programs.
function notches() {
  const { spawnSync } = require('child_process');
  const r = process.platform === 'win32'
    ? spawnSync('powershell', ['-NoProfile', '-Command', `@(Get-CimInstance Win32_Process -Filter "Name='claude-nonstop-notch.exe'" | Where-Object { $_.ExecutablePath -eq '${path.join(built, 'claude-nonstop-notch.exe')}' }).Count`], { encoding: 'utf8' })
    : spawnSync('pgrep', ['-c', '-f', path.join(built, 'claude-nonstop-notch')], { encoding: 'utf8' });
  return Number(r.stdout.trim()) || 0;
}

let api;
let token;
const send = async (stream = false) => {
  const r = await call(`${base}/v1/messages`, { method: 'POST', headers: { authorization: `Bearer ${token}` }, body: { model: 'claude-haiku-5-5', max_tokens: 20, stream, messages: [{ role: 'user', content: 'hi' }] } });
  // It answers first, and writes down who it is right after.
  await wait('the gateway to say who it is', () => pid() && alive(pid()));
  pids.add(pid());
  return r;
};
const run = (args) => new Promise((resolve) => { const c = spawn(process.execPath, [BIN, ...args], { env: process.env, stdio: 'ignore', windowsHide: true }); c.on('exit', (code) => resolve(code)); c.unref(); if (args.includes('--direct')) resolve(c); });

before(async () => {
  if (skip) return;
  api = await startFakeApi();
  process.env.CLAUDE_NONSTOP_UPSTREAM = api.url;
  token = vault.loadWithTokens().gatewayToken;
  vault.update((v) => v.keys.push(keys.newEntry(testKey('ok'), 'Backup key', 1)));
  // Nothing on the screen: the program is there for the addresses only.
  config.update((c) => { c.port = PORT; c.sleeps = true; c.accounts = [{ ...c.accounts[0], enabled: false }]; c.notch.on = false; });
});
after(() => {
  if (skip) return;
  require('../src/native').closeDoor();
  require('child_process').spawnSync(path.join(built, require('../src/native').NAMES.notch), ['--quit'], { env: process.env });
  for (const p of [...pids, pid()]) if (p && alive(p)) process.kill(p);
  if (api.close) api.close();
});

test('it sleeps when nobody uses it, and the next request wakes it without noticing', { skip, timeout: 120000 }, async () => {
  assert.equal(await run(['serve']), 0, 'the notch program answers from now on');
  assert.equal((await send()).status, 200);
  await asleep();
  assert.match(log(), /rest: nothing to do; sleeping/);

  const times = [];
  for (let i = 0; i < 5; i++) {
    const from = performance.now();
    const r = await send(i % 2 === 1);
    times.push(Math.round(performance.now() - from));
    assert.equal(r.status, 200, r.body);
    await asleep();
  }
  console.log(`answered after waking, ms: ${times.sort((a, b) => a - b).join(' ')}`);
  assert.ok(pids.size >= 5, 'a new one each time');

  // Ten at once wake one gateway, and all are answered.
  pids.clear();
  const all = await Promise.all(Array.from({ length: 10 }, () => send()));
  assert.deepEqual(all.map((r) => r.status), Array(10).fill(200));
  assert.equal(pids.size, 1);
});

test('what it knew is still known', { skip, timeout: 60000 }, async () => {
  await asleep();
  const kept = readJson(path.join(home, 'memory.json'), null);
  assert.ok(kept.events.today.requests >= 16, JSON.stringify(kept.events.today));
  assert.doesNotMatch(fs.readFileSync(path.join(home, 'memory.json'), 'utf8'), /sk-ant|"hi"/);
  const link = JSON.parse((await call(`${base}/api/app-link`, { method: 'POST', headers: { authorization: `Bearer ${vault.load().notchToken}` } })).body).url;
  assert.ok(link.startsWith(`${base}/auth?l=`), 'the page keeps its one address');
  const cookie = (await call(link)).headers['set-cookie'][0].split(';')[0];
  const page = JSON.parse((await call(`${base}/api/state`, { headers: { cookie, 'x-claude-nonstop': '1' } })).body);
  assert.ok(page.traffic.requestsToday >= 16);
});

test('an open page keeps it awake', { skip, timeout: 60000 }, async () => {
  const token2 = vault.load().uiToken;
  const cookie = (await call(`${base}/auth?t=${token2}`)).headers['set-cookie'][0].split(';')[0];
  const req = require('http').get(`${base}/api/events`, { headers: { cookie }, agent: false });
  await new Promise((resolve) => req.on('response', resolve));
  await wait('the gateway to say who it is', () => pid() && alive(pid()));
  const mine = pid();
  await nap(4000);
  assert.ok(mine && pid() === mine && alive(mine));
  req.destroy();
  await asleep();
});

test('when the notch program is gone, the gateway answers by itself', { skip, timeout: 60000 }, async () => {
  assert.equal((await send()).status, 200);
  const mine = pid();
  const gone = require('child_process').spawnSync(path.join(built, require('../src/native').NAMES.notch), ['--quit'], { env: process.env });
  assert.equal(gone.status, 0);
  await wait('it to take over', () => /answering directly from now on/.test(log()));
  await wait('it to answer', async () => (await call(`${base}/health`).catch(() => ({ status: 0 }))).status === 200);
  assert.equal(JSON.parse((await call(`${base}/health`)).body).pid, mine);
  await nap(3000);
  assert.ok(alive(mine), 'and it stays awake');
});

test('switched off and on while it runs', { skip, timeout: 90000 }, async () => {
  // It runs by itself now. Off and on again: the notch program takes the addresses from it.
  config.update((c) => (c.sleeps = false));
  await nap(500);
  config.update((c) => (c.sleeps = true));
  const before = pid();
  let bad = 0;
  await wait('the other one', async () => {
    const r = await call(`${base}/health`).catch(() => null);
    if (!r) bad++;
    return r && JSON.parse(r.body).pid !== before;
  });
  assert.equal((await send()).status, 200);
  await wait('the first one to end', () => !alive(before));
  await asleep();
  // Off: the gateway keeps the addresses, and nothing sleeps any more.
  assert.equal((await send()).status, 200);
  config.update((c) => (c.sleeps = false));
  await wait('the addresses to change hands', () => (log().match(/answering directly from now on/g) || []).length === 2);
  await wait('it to answer', async () => (await call(`${base}/health`).catch(() => ({ status: 0 }))).status === 200);
  await nap(2500);
  assert.equal((await send()).status, 200);
  assert.ok(alive(pid()));
  assert.equal(fs.existsSync(path.join(home, 'door.json')), false);
  console.log(`refused while changing hands: ${bad}`);
  // The notch and the widget are off as well, so now there's no reason left for the program.
  await wait('the notch program to end', () => notches() === 0);
});
