'use strict';

// A terminal session whose turn ended because of the connection: the conversation stays on its
// line, carries on once the connection is back, and only once for each failure.

const { test, before, after } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const path = require('path');
const { isolate, installFakeClaude, testKey, freePort, runCli, readFakeLog } = require('./helpers');
const { startFlaky } = require('./flaky');

const { root } = isolate();
const vault = require('../src/vault');
const keys = require('../src/keys');
const config = require('../src/config');
const accounts = require('../src/accounts');
const state = require('../src/state');
const supervise = require('../src/supervise');

const failFile = path.join(root, 'fails.txt');
const offlineFile = path.join(root, 'offline.txt');
const CUT = 'API Error: Connection lost mid-response. The response above may be incomplete.';
let service;
let work;

before(async () => {
  service = await startFlaky();
  Object.assign(process.env, { CLAUDE_NONSTOP_CLAUDE: installFakeClaude(root), CLAUDE_NONSTOP_UPSTREAM: service.url, CLAUDE_NONSTOP_PORT: String(await freePort()), CLAUDE_NONSTOP_RECONNECT_MS: '50,100' });
  work = accounts.createProfile('Work');
  config.update((c) => c.accounts.push(work));
  vault.update((v) => (v.keys = [keys.newEntry(testKey('ok'), 'Personal', 1)]));
});
after(() => service.close());

async function setup({ fails }) {
  fs.rmSync(process.env.FAKE_CLAUDE_LOG, { force: true });
  fs.rmSync(offlineFile, { force: true });
  fs.rmSync(path.join(process.env.CLAUDE_NONSTOP_HOME, 'state.json'), { force: true });
  fs.writeFileSync(failFile, String(fails));
  await service.up();
}
const goOffline = async () => {
  await service.down();
  fs.writeFileSync(offlineFile, '');
};
const goOnline = async () => {
  await service.up();
  fs.rmSync(offlineFile, { force: true });
};
const run = (env = {}) => runCli(['run'], { env: { CLAUDE_NONSTOP_SUPERVISE: '1', FAKE_CLAUDE_FAIL_FILE: failFile, FAKE_CLAUDE_OFFLINE_FILE: offlineFile, FAKE_CLAUDE_FAIL_TEXT: CUT, FAKE_CLAUDE_WAIT_MS: '2500', ...env } });
const sessions = () => readFakeLog().filter((e) => e.kind === 'session');
const happened = (kind) => until(() => readFakeLog().some((e) => e.kind === kind));
const until = async (what) => {
  for (let i = 0; i < 400 && !what(); i++) await new Promise((r) => setTimeout(r, 25));
};
const notMoved = () => {
  assert.deepEqual([...new Set(sessions().map((s) => `${s.account}:${Boolean(s.env.ANTHROPIC_AUTH_TOKEN || s.helperOutput)}`))], ['default:false'], 'always on Main account, never on a key');
  assert.deepEqual(Object.values(state.load().accounts).filter((a) => !a.ok), [], 'and nothing was marked');
};

test('a reply that was cut off: the same conversation carries on, on the same line, once', async () => {
  await setup({ fails: 1 });
  const r = await run();
  assert.equal(r.code, 0, r.stderr);
  const [first, second, ...more] = sessions();
  assert.equal(more.length, 0);
  assert.deepEqual(second.args.slice(-3), ['--resume', first.session, supervise.CONTINUE_PROMPT]);
  assert.match(r.stderr, /the last reply was cut off, so this conversation carries on/);
  assert.doesNotMatch(r.stderr, /limit|continues on/);
  // The failure is dealt with once: the reopened session doesn't see it again.
  const log = fs.readFileSync(path.join(process.env.CLAUDE_NONSTOP_HOME, 'claude-nonstop.log'), 'utf8');
  assert.equal(log.match(/the turn ended because of the connection/g).length, 1);
  assert.doesNotMatch(log, /the turn failed again/);
  notMoved();
});

test('a service that keeps breaking off never makes a loop', async () => {
  await setup({ fails: 5 });
  const r = await run({ FAKE_CLAUDE_WAIT_MS: '1500' });
  assert.equal(r.code, 0, r.stderr);
  assert.equal(sessions().length, 2, 'continued once, then left as it is');
  assert.equal(readFakeLog().filter((e) => e.kind === 'left alone').length, 1);
  notMoved();
});

test('offline: waits, marks nothing, moves nowhere, and carries on when the connection is back', async () => {
  await setup({ fails: 1 });
  const text = "API Error: Can't reach the API server — check your internet or DNS (ENOTFOUND)";
  const going = run({ FAKE_CLAUDE_FAIL_OFFLINE: '1', FAKE_CLAUDE_FAIL_TEXT: text, FAKE_CLAUDE_WAIT_MS: '15000' });
  await until(() => sessions().length === 1);
  await goOffline();
  await happened('failed');
  await new Promise((r) => setTimeout(r, 1200));
  assert.equal(sessions().length, 1, 'still waiting');
  await goOnline();
  const r = await going;
  assert.equal(r.code, 0, r.stderr);
  assert.equal(sessions().length, 2);
  assert.match(r.stderr, /the connection is back, so this conversation carries on/);
  notMoved();
});

test('offline while the account is said to be at its limit: a failed check is not a limit', async () => {
  await setup({ fails: 1 });
  // Any failure at all, seen while nothing can be reached.
  const going = run({ FAKE_CLAUDE_FAIL_OFFLINE: '1', FAKE_CLAUDE_FAIL_TEXT: 'API Error: Request rejected (429)', FAKE_CLAUDE_FAIL_ERROR: 'rate_limit', FAKE_CLAUDE_WAIT_MS: '15000' });
  await until(() => sessions().length === 1);
  await goOffline();
  await happened('failed');
  await new Promise((r) => setTimeout(r, 1200));
  await goOnline();
  const r = await going;
  assert.equal(r.code, 0, r.stderr);
  notMoved();
});

test('you typed something while it waited: it leaves you alone', async () => {
  await setup({ fails: 1 });
  const going = run({ FAKE_CLAUDE_FAIL_OFFLINE: '1', FAKE_CLAUDE_FAIL_TYPES_MS: '900', FAKE_CLAUDE_WAIT_MS: '6000' });
  await until(() => sessions().length === 1);
  await goOffline();
  await happened('typed');
  await new Promise((r) => setTimeout(r, 600));
  await goOnline();
  const r = await going;
  assert.equal(r.code, 0, r.stderr);
  assert.equal(sessions().length, 1);
});

test('starting a session with no connection: it starts on your first line, and says why', async () => {
  await setup({ fails: 0 });
  await goOffline();
  const r = await run();
  await goOnline();
  assert.equal(r.code, 0, r.stderr);
  assert.match(r.stderr, /no internet connection\. Starting on Main account anyway: it carries on when you're back online\./);
  assert.doesNotMatch(r.stderr, /ENOTFOUND|usage left/);
  notMoved();
});

test("knows a lost connection by Claude Code's own words, and leaves other failures alone", () => {
  const lost = (message) => supervise.lostConnection({ message });
  for (const m of [CUT, 'API Error: Connection lost before a response was produced', 'API Error: Your computer went to sleep mid-response. The response above may be incomplete.', 'API Error: The response stopped arriving. The response above may be incomplete.', "API Error: 503 No internet connection. claude-nonstop will send this again when you're back online.", "API Error: 503 Can't reach Anthropic right now, though your internet works.", 'API Error: Connection dropped (ECONNRESET). Check the gateway set in ANTHROPIC_BASE_URL, then try again.', 'API Error: No response from API (waited 3m, then 10m on the retry).']) assert.equal(lost(m), true, m);
  for (const m of ['API Error: 529 Anthropic is having problems (error 529). This is not your account.', "You've hit your session limit · resets 3:45pm", 'API Error: 402 Backup key has no credit left. Add credit in the Anthropic Console.', 'API Error: 400 messages: field required']) assert.equal(lost(m), false, m);
});

test('a session on API keys hears when a key runs out: Claude Code calls that "unknown"', () => {
  const matcher = supervise.hookSettings().StopFailure[0].matcher.split('|');
  for (const error of ['unknown', 'server_error', 'rate_limit', 'billing_error', 'authentication_failed']) assert.ok(matcher.includes(error), error);
});
