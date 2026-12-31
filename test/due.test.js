'use strict';

// What the gateway does by itself, and when: one timer for the next thing that's due, and what
// it remembers from one start to the next.

const { test, before, after } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const path = require('path');
const { isolate, startFakeApi, installFakeClaude, signInFakeAccount, readFakeLog } = require('./helpers');

const { root } = isolate();
const config = require('../src/config');
const state = require('../src/state');
const events = require('../src/events');
const due = require('../src/due');
const memory = require('../src/memory');

const MIN = 60000;
let api;
let dir;
const expires = (ms) => signInFakeAccount(dir, 'ok', { expiresAt: Date.now() + ms });
const runsOut = () => JSON.parse(fs.readFileSync(path.join(dir, '.credentials.json'), 'utf8')).claudeAiOauth.expiresAt;
const probes = () => readFakeLog().filter((e) => e.kind === 'probe').length;
const near = (a, b, by = 5000) => assert.ok(Math.abs(a - b) < by, `${new Date(a).toISOString()} should be about ${new Date(b).toISOString()}`);

before(async () => {
  api = await startFakeApi();
  process.env.CLAUDE_NONSTOP_UPSTREAM = api.url;
  process.env.CLAUDE_NONSTOP_CLAUDE = installFakeClaude(root);
  dir = path.join(root, 'account');
  fs.mkdirSync(dir, { recursive: true });
  config.update((c) => (c.accounts = [{ id: 'a', label: 'Studio', kind: 'profile', configDir: dir, enabled: true }]));
});
after(() => api.close && api.close());

test('a sign-in is renewed ten minutes before it runs out, and nothing is spent until then', async () => {
  expires(5 * 3600000);
  near(due.next().at, Date.now() + 5 * 3600000 - 10 * MIN);
  assert.equal(due.next().why, 'sign-in');
  const spent = probes();
  await due.run();
  assert.equal(probes(), spent);
  expires(2 * MIN);
  await due.run();
  assert.ok(runsOut() > Date.now() + 3600000);
  // A paused account is kept alive too.
  config.update((c) => (c.accounts[0].enabled = false));
  expires(2 * MIN);
  await due.run();
  assert.ok(runsOut() > Date.now() + 3600000);
  config.update((c) => (c.accounts[0].enabled = true));
});

test('a renewal that fails is tried again later and later, and not at all once it was refused', async () => {
  process.env.FAKE_CLAUDE_NO_RENEW = '1';
  try {
    expires(2 * MIN);
    await due.run();
    near(due.next().at, Date.now() + 5 * MIN);
    due.recall({ tries: { a: { n: 4, at: Date.now(), refused: false } } });
    near(due.next().at, Date.now() + 40 * MIN);
    due.recall({ tries: { a: { n: 10, at: Date.now(), refused: false } } });
    near(due.next().at, Date.now() + 360 * MIN);
    due.recall({ tries: { a: { n: 1, at: Date.now(), refused: true } } });
    assert.equal(due.next(), null);
    // Somebody signs in again: from now on it counts anew.
    await new Promise((resolve) => setTimeout(resolve, 30));
    expires(3600000);
    near(due.next().at, Date.now() + 50 * MIN);
  } finally {
    delete process.env.FAKE_CLAUDE_NO_RENEW;
    due.recall({});
  }
});

test('when a limit ends, the numbers are read once', async () => {
  expires(5 * 3600000);
  state.recordUsage('a', { session: { pct: 100, resetsAt: Date.now() + 20 * MIN }, week: { pct: 40, resetsAt: Date.now() + 9e8 }, at: Date.now() });
  assert.equal(due.next().why, 'limit over');
  near(due.next().at, Date.now() + 20.5 * MIN);
  state.recordUsage('a', { session: { pct: 100, resetsAt: Date.now() - 5 * MIN }, at: Date.now() - 3600000 });
  await due.run();
  assert.equal(due.next().why, 'sign-in', 'not again and again');
});

test('offline, everything waits, and longer each time', async () => {
  const link = require('../src/link');
  const [check, hold] = [link.check, link.hold];
  expires(2 * MIN);
  link.check = async () => ({ ok: false });
  link.hold = async () => 'timeout';
  try {
    const spent = probes();
    await due.run();
    near(due.next().at, Date.now() + 10 * MIN);
    await due.run();
    near(due.next().at, Date.now() + 20 * MIN);
    assert.equal(probes(), spent);
    // A computer that just woke up gets its network a moment later.
    link.hold = async () => 'back';
    await due.run();
    assert.ok(runsOut() > Date.now() + 3600000);
  } finally {
    Object.assign(link, { check, hold });
  }
});

test("the gateway remembers today's counts, what rests and what's due, and no secret or error text", () => {
  events.emit('request', { keyId: 'k', label: 'Backup key', status: 200, path: '/v1/messages' });
  events.emit('switch', { accountId: 'a', label: 'Studio', status: 429, detail: 'what the service said', text: 'Studio is at its limit.' });
  const gateway = require('../src/gateway');
  gateway.recall({ busyUntil: [['a', Date.now() + MIN], ['old', Date.now() - 1]], geminiLevelRefused: ['key:x:minimal'], lastSaid: 'x' });
  due.recall({ updateAt: 123 });
  memory.save();
  const text = fs.readFileSync(memory.FILE, 'utf8');
  assert.doesNotMatch(text, /what the service said|sk-ant|Bearer/);
  // What a new gateway would read.
  const { stdout } = require('child_process').spawnSync(process.execPath, ['-e', `const m=require(${JSON.stringify(path.join(__dirname, '..', 'src', 'memory'))});console.log(JSON.stringify([m.load(),m.load(),require(${JSON.stringify(path.join(__dirname, '..', 'src', 'events'))}).stats(),require(${JSON.stringify(path.join(__dirname, '..', 'src', 'events'))}).recent().length,require(${JSON.stringify(path.join(__dirname, '..', 'src', 'gateway'))}).remember(),require(${JSON.stringify(path.join(__dirname, '..', 'src', 'due'))}).remember().updateAt]))`], { encoding: 'utf8' });
  const [first, second, stats, recent, rests, updateAt] = JSON.parse(stdout);
  assert.deepEqual([first, second], [true, false], 'read once');
  assert.deepEqual(stats, events.stats());
  assert.equal(recent, events.recent().length);
  assert.deepEqual(rests.busyUntil.map(([id]) => id), ['a']);
  assert.deepEqual([rests.geminiLevelRefused, rests.lastSaid, updateAt], [['key:x:minimal'], 'x', 123]);
});

test('usage is read while requests go out or somebody looks, and never otherwise', async () => {
  process.env.CLAUDE_NONSTOP_USAGE_EVERY_MS = '60';
  const usage = require('../src/usage');
  expires(5 * 3600000);
  const asked = () => api.requests.filter((r) => String(r.path || r.url).includes('/oauth/usage')).length;
  const nap = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  // A busy computer may take its time.
  const until = async (n) => {
    for (let i = 0; i < 250 && asked() < n; i++) await nap(20);
    return asked() >= n;
  };
  usage.start({ now: false });
  await nap(200);
  const none = asked();
  usage.looked(true);
  assert.ok(await until(none + 3), 'again and again while the page is open');
  usage.looked(false);
  await nap(400);
  const then = asked();
  await nap(300);
  assert.equal(asked(), then, 'and then no more');
  events.emit('request', { keyId: 'k', status: 200 });
  assert.ok(await until(then + 1), 'a request brings fresh numbers');
});

test('only an open or working session keeps the gateway from sleeping', () => {
  const live = require('../src/live');
  const sleeps = require('../src/rest');
  live.clear();
  assert.equal(sleeps.busy(), null);
  // VS Code, seen by its requests: while one is under way, and not once it's quiet.
  const flight = live.flight({ headers: { 'user-agent': 'claude-cli/2.1.358 (external, claude-vscode)' } }, { client: 'claude', main: true });
  assert.equal(live.open(), true);
  assert.equal(sleeps.busy(), 'a session is open');
  flight.end({});
  assert.equal(live.open(), false);
  assert.equal(sleeps.busy(), null);
  live.clear();
});
