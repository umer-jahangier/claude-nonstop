'use strict';

// Losing the connection, and saying what really happened (native/spec/connection.md). The
// waits are shortened: in the test of the 4 minutes, one second stands for one minute.

const { test, before, after, beforeEach } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const http = require('http');
const path = require('path');
const { isolate, installFakeClaude, readFakeLog, testKey, testOpenaiKey, signInFakeAccount, signInFakeChatgpt, startFakeOpenAI, call } = require('./helpers');
const { startFlaky } = require('./flaky');

const { root } = isolate();
Object.assign(process.env, {
  CLAUDE_NONSTOP_CLAUDE: installFakeClaude(root),
  CLAUDE_NONSTOP_HOLD_MS: '1000',
  CLAUDE_NONSTOP_RECONNECT_MS: '25,50,100,200',
  CLAUDE_NONSTOP_CONNECT_MS: '400',
});
const vault = require('../src/vault');
const keys = require('../src/keys');
const state = require('../src/state');
const config = require('../src/config');
const events = require('../src/events');
const link = require('../src/link');
const transport = require('../src/transport');
const paths = require('../src/paths');
const { createServer, createContext } = require('../src/server');

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let service;
let openai;
let server;
let base;
let token;
const said = []; // everything the activity list would get

before(async () => {
  service = await startFlaky();
  openai = await startFakeOpenAI();
  Object.assign(process.env, {
    CLAUDE_NONSTOP_UPSTREAM: service.url,
    CLAUDE_NONSTOP_OPENAI_UPSTREAM: `${openai.url}/v1`,
    CLAUDE_NONSTOP_CHATGPT_UPSTREAM: `${openai.url}/backend-api/codex`,
    CLAUDE_NONSTOP_OPENAI_ISSUER: openai.url,
  });
  token = vault.loadWithTokens().gatewayToken;
  events.bus.on('event', (e) => said.push(e));
  server = createServer(createContext());
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  base = `http://127.0.0.1:${server.address().port}`;
});
after(async () => {
  server.closeAllConnections();
  await new Promise((resolve) => server.close(resolve));
  await service.close();
  await openai.close();
});
beforeEach(async () => {
  await service.up();
  service.set('ok');
  await link.look();
  service.requests.length = 0;
  openai.requests.length = 0;
  said.length = 0;
  process.env.CLAUDE_NONSTOP_INTERNET_CHECK = 'http://127.0.0.1:1';
});

// Lines in order: ['Main account', 'ok'] is a Claude account, ['chatgpt', name, kind] a ChatGPT
// one, and ['key', name, key] an API key.
function lines(...list) {
  const accounts = [];
  const entries = [];
  const order = [];
  list.forEach((l, i) => {
    if (l[0] === 'key') {
      const entry = keys.newEntry(l[2], l[1], i + 1);
      entries.push(entry);
      order.push(`key:${entry.id}`);
    } else if (l[0] === 'chatgpt') {
      accounts.push({ id: `gpt-${i}`, label: l[1], kind: 'chatgpt', provider: 'openai', enabled: true });
      signInFakeChatgpt(`gpt-${i}`, l[2], l[3] || {});
      order.push(`account:gpt-${i}`);
    } else {
      const configDir = path.join(process.env.CLAUDE_NONSTOP_HOME, 'profiles', `acct-${i}`);
      signInFakeAccount(configDir, l[1], l[2] || {});
      accounts.push({ id: `acct-${i}`, label: l[0], kind: 'profile', configDir, enabled: true });
      order.push(`account:acct-${i}`);
    }
  });
  vault.update((v) => (v.keys = entries));
  config.update((c) => {
    c.accounts = accounts.length ? accounts : [{ id: 'default', label: 'Main account', kind: 'default', enabled: false }];
    c.order = order;
    c.pinned = null;
  });
  state.clearCooldowns();
  require('../src/files').writeJson(paths.STATE, {});
}

const message = (extra = {}) => ({ model: 'claude-sonnet-5-5', max_tokens: 10, messages: [{ role: 'user', content: 'hi' }], ...extra });
const send = (body = message(), { url = '/v1/messages', headers = {} } = {}) => call(`${base}${url}`, { method: 'POST', body, headers: { 'x-api-key': token, 'user-agent': 'claude-cli/2.1.332 (external, cli)', ...headers } });
const said1 = (r) => JSON.parse(r.body).error.message;
const marks = () => {
  const s = state.load();
  return { accounts: Object.entries(s.accounts).filter(([, a]) => !a.ok), keys: Object.entries(s.keys).filter(([, k]) => k.verdict !== 'ok') };
};
const untouched = (why) => assert.deepEqual(marks(), { accounts: [], keys: [] }, why || 'nothing was marked');

// A streamed request, for what the client sees: the text so far, and how it ended.
function stream(body = message({ stream: true }), headers = {}) {
  return new Promise((resolve) => {
    const data = JSON.stringify(body);
    const req = http.request(`${base}/v1/messages`, { method: 'POST', headers: { 'content-type': 'application/json', 'content-length': Buffer.byteLength(data), 'x-api-key': token, 'user-agent': 'claude-cli/2.1.332 (external, cli)', ...headers } }, (res) => {
      let all = '';
      res.on('data', (d) => (all += d));
      res.on('end', () => resolve({ status: res.statusCode, text: all, ended: res.complete ? 'normally' : 'cut off' }));
      res.on('error', () => resolve({ status: res.statusCode, text: all, ended: 'cut off' }));
    });
    req.on('error', (err) => resolve({ status: 0, text: '', ended: err.code }));
    req.end(data);
  });
}

const NO_INTERNET = "No internet connection. claude-nonstop will send this again when you're back online.";

// ------------------------------------------------------------ waiting for the connection

test('a refused connection: the request waits, and goes out the moment the service is back', async () => {
  lines(['Main account', 'ok'], ['Work', 'ok']);
  await service.down();
  const asked = Date.now();
  const waiting = send();
  await sleep(500);
  assert.equal(link.waiting(), 1);
  await service.up();
  const back = Date.now();
  const r = await waiting;
  assert.equal(r.status, 200);
  assert.ok(Date.now() - back < 600, 'sent within the next check');
  assert.ok(Date.now() - asked >= 500);
  assert.equal(service.requests.length, 1);
  assert.equal(service.requests[0].bearer, 'sk-ant-oat-test-ok');
  untouched();
  assert.equal(state.load().inUse.line, 'account:acct-0', 'still on the same line');
  assert.equal(link.waiting(), 0);
});

test('an address that is not found, and a connection nobody answers, wait the same way', async () => {
  lines(['Main account', 'ok']);
  for (const away of ['http://nowhere.invalid:9', 'http://10.255.255.1:81']) {
    process.env.CLAUDE_NONSTOP_UPSTREAM = away;
    try {
      const waiting = send();
      await sleep(700);
      assert.equal(link.waiting(), 1, away);
      process.env.CLAUDE_NONSTOP_UPSTREAM = service.url;
      fs.utimesSync(paths.CONFIG, new Date(), new Date()); // the gateway reads its settings again
      const r = await waiting;
      // The hold was for the old address, so this one runs out; what counts is what it says.
      assert.equal(r.status, 503);
      assert.equal(said1(r), NO_INTERNET);
      untouched();
    } finally {
      process.env.CLAUDE_NONSTOP_UPSTREAM = service.url;
      fs.utimesSync(paths.CONFIG, new Date(), new Date());
    }
  }
});

test('gives up after 4 minutes with a 503 the client sends again, and that one is held again', async () => {
  // Back after "6 minutes": the first hold runs out, Claude Code sends it again, and it goes out.
  lines(['Main account', 'ok']);
  process.env.CLAUDE_NONSTOP_HOLD_MS = '4000';
  await service.down();
  const asked = Date.now();
  const first = await send();
  const took = Date.now() - asked;
  assert.ok(took >= 3900 && took < 4800, `held for the whole time, and no longer (${took} ms)`);
  assert.equal(first.status, 503);
  assert.equal(JSON.parse(first.body).error.type, 'api_error');
  assert.equal(said1(first), NO_INTERNET);
  assert.notEqual(first.headers['x-should-retry'], 'false');
  const again = send();
  await sleep(1500);
  await service.up();
  assert.equal((await again).status, 200);
  process.env.CLAUDE_NONSTOP_HOLD_MS = '1000';
  untouched();
});

test('the connection lost before the reply: sent again by itself', async () => {
  lines(['Main account', 'ok'], ['Work', 'second']);
  for (const mode of ['reset', 'headers']) {
    service.requests.length = 0;
    service.set(mode, { once: 1 });
    const r = await stream();
    assert.equal(r.status, 200, mode);
    assert.match(r.text, /All of it\./);
    assert.equal(r.ended, 'normally');
    assert.deepEqual(service.requests.map((q) => q.bearer), ['sk-ant-oat-test-ok', 'sk-ant-oat-test-ok'], `${mode}: the same line both times`);
  }
  // A whole answer that breaks off: the client has part of it, so it's the client's to send again.
  service.set('whole', { once: 1 });
  const cut = await send(message()).catch((err) => err);
  assert.ok(cut instanceof Error, 'never a short answer that looks whole');
  untouched();
});

test('a reply that breaks off partway: the client is told right away, and it is never finished or sent again', async () => {
  lines(['Main account', 'ok']);
  for (const mode of ['text', 'tool']) {
    service.requests.length = 0;
    service.set(mode, { once: 1 });
    const asked = Date.now();
    const r = await stream();
    assert.ok(Date.now() - asked < 1000, 'heard at once');
    assert.equal(r.ended, 'cut off', mode);
    assert.match(r.text, /The first half of/, 'what had come was passed on');
    assert.doesNotMatch(r.text, /message_stop|end_turn/);
    assert.equal(service.requests.length, 1, 'not sent again: that could run the same tool call twice');
  }
  untouched();
});

test('the same when the reply is translated for another client', async () => {
  lines(['key', 'Backup key', testKey('ok')]);
  for (const mode of ['text', 'tool']) {
    service.set(mode, { once: 1 });
    const r = await new Promise((resolve) => {
      const data = JSON.stringify({ model: 'claude-sonnet-5-5', stream: true, messages: [{ role: 'user', content: 'hi' }] });
      const req = http.request(`${base}/v1/chat/completions`, { method: 'POST', headers: { 'content-type': 'application/json', 'content-length': Buffer.byteLength(data), authorization: `Bearer ${token}` } }, (res) => {
        let all = '';
        res.on('data', (d) => (all += d));
        res.on('end', () => resolve({ all, complete: res.complete }));
        res.on('error', () => resolve({ all, complete: false }));
      });
      req.on('error', () => resolve({ all: '', complete: false }));
      req.end(data);
    });
    assert.equal(r.complete, false, mode);
    assert.match(r.all, /The first half of/);
    assert.doesNotMatch(r.all, /\[DONE\]|"finish_reason":"(stop|tool_calls)"/);
  }
  // A client that wanted the whole answer has nothing yet, so the request is sent again.
  service.requests.length = 0;
  const whole = await call(`${base}/v1/chat/completions`, { method: 'POST', body: { model: 'claude-sonnet-5-5', messages: [{ role: 'user', content: 'hi' }] }, headers: { authorization: `Bearer ${token}` } });
  assert.equal(whole.status, 200);
});

test('a service that takes the request and never answers is a lost connection too', async () => {
  lines(['Main account', 'ok']);
  process.env.CLAUDE_NONSTOP_FIRST_BYTE_MS = '500';
  try {
    service.set('silent', { once: 1 });
    const r = await stream();
    assert.equal(r.status, 200);
    assert.equal(service.requests.length, 2);
  } finally {
    delete process.env.CLAUDE_NONSTOP_FIRST_BYTE_MS;
  }
  untouched();
});

test('stops waiting at once when the client leaves, and then nothing is checked any more', async () => {
  lines(['Main account', 'ok']);
  await service.down();
  const body = JSON.stringify(message());
  const req = http.request(`${base}/v1/messages`, { method: 'POST', headers: { 'content-type': 'application/json', 'content-length': Buffer.byteLength(body), 'x-api-key': token } });
  req.on('error', () => {});
  req.end(body);
  await sleep(400);
  assert.equal(link.waiting(), 1);
  req.destroy();
  await sleep(100);
  assert.equal(link.waiting(), 0);
  await service.up();
  const before = service.connections();
  let connected = 0;
  const net = require('net');
  const real = net.connect;
  net.connect = (...a) => (connected++, real(...a));
  await sleep(500);
  net.connect = real;
  assert.equal(connected, 0, 'no checks while nobody waits');
  assert.equal(service.requests.length, 0, 'and the request is not sent for nobody');
  assert.equal(service.connections(), before);
});

test('ten requests waiting share one check, and all go out', async () => {
  lines(['Main account', 'ok']);
  process.env.CLAUDE_NONSTOP_HOLD_MS = '4000';
  await service.down();
  const net = require('net');
  const real = net.connect;
  let checks = 0;
  net.connect = (...a) => (checks++, real(...a));
  try {
    const all = Array.from({ length: 10 }, () => send());
    await sleep(400); // each has found out by itself by now
    assert.equal(link.waiting(), 10);
    checks = 0;
    await sleep(900);
    const during = checks;
    // At most one check every 200 ms for the service, and one look at the internet for the words.
    assert.ok(during <= 8, `${during} checks for ten requests in 0.9 s`);
    await service.up();
    const done = await Promise.all(all);
    assert.deepEqual(done.map((r) => r.status), Array(10).fill(200));
    assert.equal(service.requests.length, 10);
  } finally {
    net.connect = real;
    process.env.CLAUDE_NONSTOP_HOLD_MS = '1000';
  }
  untouched();
});

test('a dead kept connection is not used again', async () => {
  lines(['Main account', 'ok']);
  assert.equal((await send()).status, 200);
  assert.ok(service.connections() >= 1, 'kept for the next request');
  // The computer slept: the clock jumped, and the other side is long gone.
  const now = Date.now;
  Date.now = () => now() + 60000;
  try {
    transport.dropIdle({ olderThanMs: 30000 });
  } finally {
    Date.now = now;
  }
  await sleep(50);
  assert.equal(service.connections(), 0);
  // The service closed it meanwhile: a new one is opened, and nobody notices.
  assert.equal((await send()).status, 200);
  await service.down();
  await service.up();
  assert.equal((await send()).status, 200);
});

test('nothing of claude-nonstop keeps checking after all of this', () => {
  assert.equal(link.waiting(), 0);
  assert.equal(transport.underWay(), 0);
});

// ------------------------------------------------------------ whose fault it is

test('an expired sign-in while offline: not refused, not signed out, and renewed when it can be', async () => {
  lines(['Main account', 'ok', { expiresAt: Date.now() - 3600000 }], ['key', 'Backup key', testKey('ok')]);
  await service.down();
  const probes = () => readFakeLog().filter((e) => e.kind === 'probe').length;
  const before = probes();
  const waiting = send();
  await sleep(500);
  assert.equal(probes(), before, "Claude Code isn't started just to find out there is no connection");
  await service.up();
  const r = await waiting;
  assert.equal(r.status, 200);
  assert.equal(service.requests.find((q) => q.url === '/v1/messages').bearer, 'sk-ant-oat-test-ok', 'on the account, not on the key after it');
  untouched();
});

test("the same for a ChatGPT sign-in: only a refusal by OpenAI is a refusal", async () => {
  lines(['chatgpt', 'Side projects', 'stale', { expiresAt: Date.now() - 1000 }]);
  const issuer = process.env.CLAUDE_NONSTOP_OPENAI_ISSUER;
  process.env.CLAUDE_NONSTOP_OPENAI_ISSUER = 'http://127.0.0.1:1';
  try {
    const r = await send();
    assert.equal(r.status, 503);
    assert.equal(said1(r), NO_INTERNET);
    untouched();
  } finally {
    process.env.CLAUDE_NONSTOP_OPENAI_ISSUER = issuer;
  }
  assert.equal((await send()).status, 200, 'works as soon as the connection does');
  // Refused by OpenAI: signed out, and it says where to sign in.
  lines(['chatgpt', 'Side projects', 'stale', { expiresAt: Date.now() - 1000 }]);
  vault.update((v) => (v.accounts['gpt-0'].refreshToken = 'revoked'));
  const out = await send();
  assert.equal(out.status, 424);
  assert.equal(said1(out), 'Side projects is signed out. Sign in again in claude-nonstop.');
});

test('one service down while another works: the next line takes over, and only while it is needed', async () => {
  lines(['Main account', 'ok'], ['chatgpt', 'Side projects', 'ok']);
  process.env.CLAUDE_NONSTOP_INTERNET_CHECK = openai.url;
  await service.down();
  const r = await send();
  assert.equal(r.status, 200);
  assert.equal(openai.requests.length, 1);
  untouched();
  await service.up();
  await send();
  assert.equal(service.requests.length, 1, 'back on the first line with the next request');
});

test('a connection that only blinks never moves the request to another service', async () => {
  lines(['Main account', 'ok'], ['chatgpt', 'Side projects', 'ok']);
  service.set('reset', { once: 1 });
  const r = await send();
  assert.equal(r.status, 200);
  assert.equal(service.requests.length, 2);
  assert.equal(openai.requests.length, 0);
});

test("only one service unreachable, and no other line: says so, and that the internet works", async () => {
  lines(['Main account', 'ok']);
  process.env.CLAUDE_NONSTOP_INTERNET_CHECK = openai.url;
  await service.down();
  const r = await send();
  assert.equal(r.status, 503);
  assert.match(said1(r), /^Can't reach Anthropic right now, though your internet works\./);
});

test('the service has problems of its own: its status goes on, with whose fault it is', async () => {
  lines(['Main account', 'ok'], ['Work', 'ok']);
  service.set('status', { status: 529, headers: { 'retry-after': '3' } });
  const r = await send();
  assert.equal(r.status, 529);
  assert.equal(said1(r), 'Anthropic is having problems (error 529). This is not your account.');
  assert.equal(r.headers['retry-after'], '3');
  assert.equal(service.requests.length, 1, 'another account of the same service would do no better');
  untouched();
});

test('every account at its limit: when each is back, soonest first, and it is not a billing problem', async () => {
  lines(['Work', 'ok'], ['Main account', 'ok']);
  const soon = Date.now() + 90 * 60000;
  const later = Date.now() + 3 * 3600000;
  const limit = (at) => ({ status: 429, body: { type: 'error', error: { type: 'rate_limit_error', message: "You've hit your limit" } }, headers: { 'anthropic-ratelimit-unified-status': 'rejected', 'anthropic-ratelimit-unified-reset': String(Math.round(at / 1000)) } });
  service.set('status', limit(later));
  // The first line asked is Work; Main account's limit ends sooner.
  const seen = [];
  const orig = service.requests.push.bind(service.requests);
  service.requests.push = (q) => {
    seen.push(q);
    Object.assign(service, limit(seen.length === 1 ? later : soon));
    return orig(q);
  };
  const r = await send();
  delete service.requests.push;
  const { clock } = require('../src/causes');
  const at = (t) => clock(Math.round(t / 1000) * 1000);
  assert.equal(r.status, 429);
  assert.equal(JSON.parse(r.body).error.type, 'rate_limit_error');
  assert.equal(r.headers['x-should-retry'], 'false');
  const back = /^\d/.test(at(later)) ? `at ${at(later)}` : at(later);
  assert.equal(said1(r), `Main account is at its limit until ${at(soon)}. Work is back ${back}.`);
  assert.equal(state.load().accounts['acct-1'].until, Math.round(soon / 1000) * 1000);
  // Asked again: the same words, from what is remembered, and the activity list isn't told twice.
  service.requests.length = 0;
  assert.equal(said1(await send()), said1(r));
  assert.equal(service.requests.length, 0);
  assert.equal(said.filter((e) => e.type === 'exhausted').length, 1);
  assert.equal(said.find((e) => e.type === 'exhausted').message, said1(r));
});

test('a limit that has ended is not held against the account', async () => {
  lines(['Main account', 'ok']);
  state.recordAccount('acct-0', { ok: false, reason: 'usage limit reached: x', until: Date.now() - 1000 });
  assert.equal((await send()).status, 200);
});

test('mixed causes: one short line for each, and the connection comes first when it is one of them', async () => {
  lines(['Main account', 'ok'], ['key', 'Backup key', testKey('ok')], ['key', 'Old key', testOpenaiKey('invalid')], ['chatgpt', 'Side projects', 'limited']);
  state.recordKey(vault.load().keys[0].id, { verdict: 'used-up', status: 400, detail: 'Your credit balance is too low' });
  await service.down();
  process.env.CLAUDE_NONSTOP_INTERNET_CHECK = openai.url;
  const r = await send();
  assert.equal(r.status, 503, 'about the connection, not about billing');
  const [first, ...rest] = said1(r).split('\n');
  assert.match(first, /^Can't reach Anthropic right now, though your internet works\./);
  assert.equal(rest.length, 2);
  assert.match(rest[0], /^Side projects is at its limit until /);
  assert.equal(rest[1], "OpenAI didn't accept Old key. It may have been deleted or replaced. Add a new one in claude-nonstop.");
  await service.up();
  service.set('status', { status: 401, body: { type: 'error', error: { type: 'authentication_error', message: 'OAuth token revoked' } } });
  const later = await send();
  assert.equal(later.status, 429);
  assert.deepEqual(said1(later).split('\n').slice(1), [
    'Main account is signed out. Sign in again in claude-nonstop.',
    'Backup key has no credit left. Add credit in the Anthropic Console.',
    "OpenAI didn't accept Old key. It may have been deleted or replaced. Add a new one in claude-nonstop.",
  ]);
});

test('nothing switched on, and nothing added at all: says which, and where to fix it', async () => {
  lines(['Main account', 'ok']);
  config.update((c) => (c.accounts[0].enabled = false));
  let r = await send();
  assert.equal(r.status, 424);
  assert.equal(said1(r), 'Every account and API key is paused. Turn one back on in claude-nonstop.');
  r = await send(message(), { headers: { 'x-claude-nonstop-line': 'account:gone' } });
  assert.match(said1(r), /^The account this session runs on was paused or removed\./);
  r = await send(message(), { headers: { 'x-claude-nonstop-keys': 'gone' } });
  assert.match(said1(r), /^The API keys this session runs on were paused or removed\./);
});

test('a proxy or firewall that answers instead of the service says nothing about the account', async () => {
  lines(['Main account', 'ok']);
  service.set('status', { status: 403, body: '<html><title>Blocked</title></html>' });
  const r = await send();
  assert.equal(r.status, 503);
  assert.match(said1(r), /^Something on your network stopped the request before it reached Anthropic\./);
  untouched();
});

test('token counting is answered at once: Claude Code estimates the count by itself', async () => {
  lines(['Main account', 'ok']);
  await service.down();
  const asked = Date.now();
  const r = await send(message(), { url: '/v1/messages/count_tokens' });
  assert.ok(Date.now() - asked < 1500);
  assert.equal(r.status, 503);
  assert.equal(said1(r), NO_INTERNET);
  // The same causes as for a message, not "billing".
  await service.up();
  config.update((c) => (c.accounts[0].enabled = false));
  const paused = await send(message(), { url: '/v1/messages/count_tokens' });
  assert.equal(paused.status, 424);
});

test('a request on its own Claude.ai sign-in waits for the connection too', async () => {
  await service.down();
  const waiting = call(`${base}/v1/messages`, { method: 'POST', body: message(), headers: { authorization: 'Bearer sk-ant-oat-test-ok', 'user-agent': 'claude-cli/2.1.332' } });
  await sleep(300);
  await service.up();
  assert.equal((await waiting).status, 200);
});

test('Codex hears it in its own format', async () => {
  lines(['chatgpt', 'Side projects', 'limited']);
  const r = await call(`${base}/v1/responses`, { method: 'POST', body: { model: 'gpt-5.5', input: 'hi', stream: true }, headers: { authorization: `Bearer ${token}`, 'user-agent': 'codex_cli_rs/0.164.0' } });
  assert.equal(r.status, 429);
  const { error } = JSON.parse(r.body);
  assert.match(error.message, /^Side projects is at its limit until /);
  assert.equal(error.type, 'usage_limit_reached');
  assert.ok(error.resets_at * 1000 > Date.now());
});

// ------------------------------------------------------------ what is said, and how often

test('the activity list hears once that the connection is lost, and once that it is back', async () => {
  lines(['Main account', 'ok']);
  process.env.CLAUDE_NONSTOP_HOLD_MS = '4000'; // it's said after a quarter of this, 1 s
  await service.down();
  const waiting = [send(), send(), send()];
  await sleep(1300);
  await service.up();
  await Promise.all(waiting);
  process.env.CLAUDE_NONSTOP_HOLD_MS = '1000';
  const about = said.filter((e) => e.type === 'connection');
  assert.deepEqual(about.map((e) => [e.state, e.kind]), [['lost', 'internet'], ['back', 'internet']]);
  assert.equal(said.filter((e) => e.type === 'exhausted' || e.type === 'switch').length, 0, 'and nothing about limits, credit or moving');
});

test('a blink of the connection is not worth a word', async () => {
  lines(['Main account', 'ok']);
  service.set('reset', { once: 1 });
  assert.equal((await send()).status, 200);
  assert.equal(said.filter((e) => e.type === 'connection').length, 0);
});

test('no message for people carries network codes, and the log does', async () => {
  const log = fs.readFileSync(paths.LOG, 'utf8');
  assert.match(log, /ECONNREFUSED/);
  for (const e of said) assert.doesNotMatch(JSON.stringify(e.text || e.message || ''), /ENOTFOUND|ECONN|upstream|getaddrinfo/i);
});
