'use strict';

// What the notch shows (native/spec/live-state.md): the states, who may ask for what, and that
// nothing a hook carries ends up anywhere it shouldn't.

const { test, before, after, beforeEach } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const http = require('http');
const path = require('path');
const { spawn } = require('child_process');
const { isolate, installFakeClaude, startFakeApi, testKey, signInFakeAccount, call, freePort, BIN } = require('./helpers');

const { root } = isolate();
process.env.CLAUDE_NONSTOP_CLAUDE = installFakeClaude(root);
const vault = require('../src/vault');
const keys = require('../src/keys');
const config = require('../src/config');
const state = require('../src/state');
const events = require('../src/events');
const link = require('../src/link');
const live = require('../src/live');
const paths = require('../src/paths');
const { createServer, createContext } = require('../src/server');

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let api;
let server;
let base;
let tokens;

before(async () => {
  api = await startFakeApi();
  process.env.CLAUDE_NONSTOP_UPSTREAM = api.url;
  tokens = vault.loadWithTokens();
  server = createServer(createContext());
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  base = `http://127.0.0.1:${server.address().port}`;
});
after(async () => {
  server.closeAllConnections();
  await new Promise((resolve) => server.close(resolve));
  await api.close();
});
beforeEach(() => {
  live.clear();
  setUp([['Main account', 'ok'], ['Studio', 'ok']]);
});

function setUp(list, withKeys = []) {
  config.update((c) => {
    c.accounts = list.map(([label, kind], i) => {
      const configDir = path.join(process.env.CLAUDE_NONSTOP_HOME, 'profiles', `acct-${i}`);
      signInFakeAccount(configDir, kind);
      return { id: `a${i}`, label, kind: 'profile', configDir, enabled: true };
    });
    delete c.order;
    c.pinned = null;
  });
  vault.update((v) => (v.keys = withKeys.map(([label, kind], i) => keys.newEntry(testKey(kind), label, i))));
  require('../src/files').writeJson(paths.STATE, {});
}

const S = 'session-1';
const post = (body, { token = tokens.hookToken, pid = process.pid } = {}) => call(`${base}/hook`, { method: 'POST', body, headers: { authorization: `Bearer ${token}`, 'x-session-pid': String(pid) } });
const hook = async (event, extra = {}, session = S) => {
  const r = await post({ session_id: session, cwd: 'C:\\work\\api-server', transcript_path: 'x', permission_mode: 'default', hook_event_name: event, ...extra });
  await sleep(5);
  return r;
};
const first = () => live.snapshot().sessions[0];
const shows = (st, detail) => assert.deepEqual([first().state, first().detail], [st, detail]);

// ------------------------------------------------------------ hooks

test('each hook event gives its state', async () => {
  assert.equal(live.snapshot().state, 'idle');
  let r = await hook('UserPromptSubmit', { prompt: 'do it' });
  assert.equal(r.status, 204);
  assert.equal(r.body, '', 'any body would be read as a decision or an error');
  assert.equal(first().name, 'api-server', "the last folder of the session's place");
  shows('thinking', null);
  const tool = (tool_name, tool_input = {}) => hook('PreToolUse', { tool_name, tool_input });
  await tool('Edit', { file_path: '/home/me/src/router.js' });
  shows('working', 'Editing router.js');
  await tool('Bash', { command: 'npm test -- --watch=false' });
  shows('working', 'Running npm test');
  await tool('Read', { file_path: 'a.js' });
  shows('working', 'Reading a.js');
  await tool('Read', { file_path: 'b.js' });
  await tool('Read', { file_path: 'c.js' });
  shows('working', 'Reading 3 files');
  await tool('Grep', { pattern: 'secret' });
  shows('working', 'Searching');
  await tool('mcp__linear_app__list_issues');
  shows('working', 'Using linear app');
  await hook('PostToolBatch', { tool_calls: [] });
  shows('thinking', null);
  await tool('AskUserQuestion');
  shows('needs', 'Has a question for you');
  await tool('ExitPlanMode');
  shows('needs', 'Has a plan for you');
  await hook('PermissionRequest', { tool_name: 'Bash', tool_input: { command: 'git push origin main' } });
  shows('needs', 'May it run git push?');
  await hook('Stop', { last_assistant_message: 'done' });
  shows('idle', null);
  await hook('UserPromptSubmit');
  await hook('Interrupt', { source: 'user', reason: 'stop' });
  shows('idle', null);
  await hook('SessionEnd', { reason: 'other' });
  assert.equal(live.snapshot().sessions.length, 0);
});

test('a turn that fails: red only when no line is left', async () => {
  await hook('StopFailure', { error: 'rate_limit' });
  shows('thinking', 'Moving to Studio');
  assert.equal(live.snapshot().state, 'thinking', 'another account can take over');
  const limit = { ok: false, reason: 'usage limit reached: x', until: Date.now() + 3600000 };
  state.recordAccount('a0', limit);
  state.recordAccount('a1', limit);
  await hook('StopFailure', { error: 'rate_limit' });
  assert.equal(live.snapshot().state, 'limit');
  // One is back: the session isn't red any more, and says where it's going.
  state.recordAccount('a1', { ok: true, reason: '' });
  shows('thinking', 'Moving to Studio');
  await hook('StopFailure', { error: 'authentication_failed' });
  shows('needs', 'Sign in again');
  await hook('StopFailure', { error: 'server_error' });
  shows('idle', 'Its last reply broke off');
  await hook('StopFailure', { error: 'invalid_request' });
  shows('idle', 'Stopped with an error');
});

test('the highest state of several sessions wins', async () => {
  await hook('Stop', {}, 'a');
  await hook('UserPromptSubmit', {}, 'b');
  assert.equal(live.snapshot().state, 'thinking');
  await hook('PreToolUse', { tool_name: 'Edit', tool_input: { file_path: 'x.js' } }, 'c');
  assert.equal(live.snapshot().state, 'working');
  await hook('PermissionRequest', { tool_name: 'Bash', tool_input: { command: 'ls' } }, 'd');
  const s = live.snapshot();
  assert.equal(s.state, 'needs');
  assert.deepEqual(s.sessions.map((x) => x.state), ['needs', 'working', 'thinking', 'idle']);
});

test('an approved permission: shown as working once its terminal was in front, though no event says so', async () => {
  await hook('PermissionRequest', { tool_name: 'Bash', tool_input: { command: 'cargo build --release' } });
  const answered = (session, token = tokens.notchToken) => call(`${base}/api/answered`, { method: 'POST', body: { session }, headers: { authorization: `Bearer ${token}` } });
  assert.deepEqual(JSON.parse((await answered(S)).body), { ok: true });
  shows('working', 'Running cargo build');
  // A question isn't answered by looking at it.
  await hook('PreToolUse', { tool_name: 'AskUserQuestion' });
  assert.deepEqual(JSON.parse((await answered(S)).body), { ok: false });
  assert.equal(first().state, 'needs');
});

test('a session whose terminal is gone is dropped, without anything looking for it on a timer', async () => {
  const child = spawn(process.execPath, ['-e', 'setTimeout(()=>{},60000)'], { stdio: 'ignore' });
  await post({ session_id: 'gone', cwd: '/x/other', hook_event_name: 'UserPromptSubmit' }, { pid: child.pid });
  await hook('UserPromptSubmit');
  assert.equal(live.snapshot().sessions.length, 2);
  child.kill();
  await new Promise((r) => child.on('exit', r));
  assert.deepEqual(live.snapshot().sessions.map((s) => s.name), ['api-server']);
});

test("details never carry more than a program's name and a plain word", () => {
  for (const [line, shown] of [
    ['npm test', 'Running npm test'],
    ['npm run build:web', 'Running npm run'],
    ['git push origin main', 'Running git push'],
    ['node server.js --port 3000', 'Running node server.js'],
    ['/usr/local/bin/python3 manage.py migrate', 'Running python3 manage.py'],
    ['C:\\tools\\cargo.exe build', 'Running a command'],
    ['cargo.exe build', 'Running cargo build'],
    ['mysql -pHunter2 db', 'Running mysql'],
    ['echo sk-ant-api03-abcdefgh1234', 'Running echo'],
    ['curl https://user:pass@host/x', 'Running curl'],
    ['TOKEN=abc npm publish', 'Running a command'],
    ['"C:\\Program Files\\x.exe" go', 'Running a command'],
    ['cat <<EOF', 'Running cat'],
    ['', 'Running a command'],
  ]) assert.equal(live.command(line), shown, line);
  assert.ok(live.command(`${'x'.repeat(50)} test`).length <= 32);
});

test('nothing a hook carries reaches a log, a file or the snapshot', async () => {
  const secret = 'HUNTER2-do-not-keep-me';
  await hook('UserPromptSubmit', { prompt: secret });
  await hook('PreToolUse', { tool_name: 'Write', tool_input: { file_path: 'notes.txt', content: secret } });
  await hook('PreToolUse', { tool_name: 'Bash', tool_input: { command: `deploy --token ${secret}` } });
  await hook('PermissionRequest', { tool_name: 'Bash', tool_input: { command: `curl -H "x: ${secret}"` } });
  await hook('PostToolBatch', { tool_calls: [{ tool_name: 'Read', tool_response: secret }] });
  await hook('StopFailure', { error: 'unknown', error_details: secret, last_assistant_message: secret });
  await post(`{"session_id": "bad", ${secret}`);
  await sleep(50);
  assert.ok(!JSON.stringify(live.snapshot()).includes(secret));
  assert.ok(!JSON.stringify(events.recent()).includes(secret));
  const walk = (dir) => fs.readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(path.join(dir, e.name)) : [path.join(dir, e.name)]));
  for (const file of walk(process.env.CLAUDE_NONSTOP_HOME)) assert.ok(!fs.readFileSync(file).includes(secret), file);
});

test('a huge body is answered as fast as a small one, and only its start is read', async () => {
  const big = 'y'.repeat(6 * 1024 * 1024);
  const r = await hook('PostToolBatch', { tool_calls: [{ tool_response: big }] });
  assert.equal(r.status, 204);
  shows('thinking', null);
  await hook('PreToolUse', { tool_name: 'Write', tool_input: { file_path: '/x/big.txt', content: big } });
  shows('working', 'Editing big.txt');
});

test('Claude Code waits 5 ms or less for a hook', async () => {
  const agent = new http.Agent({ keepAlive: true });
  const body = JSON.stringify({ session_id: S, cwd: '/x/y', hook_event_name: 'PreToolUse', tool_name: 'Edit', tool_input: { file_path: 'a.js', new_string: 'z'.repeat(4000) } });
  const one = () =>
    new Promise((resolve, reject) => {
      const at = process.hrtime.bigint();
      const req = http.request(`${base}/hook`, { method: 'POST', agent, headers: { authorization: `Bearer ${tokens.hookToken}`, 'x-session-pid': String(process.pid), 'content-length': Buffer.byteLength(body) } }, (res) => {
        res.resume();
        res.on('end', () => resolve(Number(process.hrtime.bigint() - at) / 1e6));
      });
      req.on('error', reject);
      req.end(body);
    });
  const times = [];
  for (let i = 0; i < 200; i++) times.push(await one());
  agent.destroy();
  times.sort((a, b) => a - b);
  assert.ok(times[100] < 5, `half of them within ${times[100].toFixed(2)} ms`);
});

// ------------------------------------------------------------ traffic

const message = (extra = {}) => ({ model: 'claude-sonnet-5-5', max_tokens: 10, stream: true, messages: [{ role: 'user', content: 'run the tool' }], tools: [{ name: 'Bash', input_schema: { type: 'object', properties: { command: { type: 'string' } } } }], ...extra });
const ask = (body, headers) => call(`${base}/v1/messages`, { method: 'POST', body, headers: { 'x-api-key': tokens.gatewayToken, ...headers } });
const VSCODE = { 'user-agent': 'claude-cli/2.1.358 (external, claude-vscode, agent-sdk/0.3.358)', 'x-claude-code-session-id': 'vs-1' };

test('a tool that sends no hooks is seen by its requests: thinking, then working while it runs a tool, then idle', async () => {
  setUp([['Main account', 'tools']]);
  const seen = [];
  const stop = live.watch((t) => seen.push(JSON.parse(t).state));
  await ask(message(), VSCODE);
  assert.deepEqual([first().name, first().state, first().detail], ['VS Code', 'working', 'Using a tool']);
  await ask(message({ messages: [{ role: 'user', content: 'go' }, { role: 'assistant', content: [{ type: 'tool_use', id: 'toolu_1', name: 'Bash', input: {} }] }, { role: 'user', content: [{ type: 'tool_result', tool_use_id: 'toolu_1', content: 'hi' }] }] }), VSCODE);
  shows('idle', null);
  await sleep(300);
  stop();
  assert.equal(seen[0], 'idle');
  assert.equal(seen.at(-1), 'idle');
  // Something small on the side (a title) isn't Claude working.
  setUp([['Main account', 'ok']]);
  await ask(message({ tools: undefined }), { ...VSCODE, 'x-claude-code-session-id': 'other' });
  assert.equal(live.snapshot().sessions.length, 1);
});

test("a session with hooks isn't shown twice when its requests come through here as well", async () => {
  await hook('PreToolUse', { tool_name: 'Edit', tool_input: { file_path: 'a.js' } }, 'both');
  await ask(message(), { 'user-agent': 'claude-cli/2.1.332 (external, cli)', 'x-claude-code-session-id': 'both' });
  assert.equal(live.snapshot().sessions.length, 1);
  shows('working', 'Editing a.js');
});

test('stopping a turn is seen by its dropped request, for a Claude Code that has no event for it', async () => {
  const slow = http.createServer(() => {}).listen(0, '127.0.0.1');
  await new Promise((r) => slow.on('listening', r));
  process.env.CLAUDE_NONSTOP_UPSTREAM = `http://127.0.0.1:${slow.address().port}`;
  fs.utimesSync(paths.CONFIG, new Date(), new Date());
  try {
    await hook('UserPromptSubmit', {}, 'stopped');
    const body = JSON.stringify(message());
    const req = http.request(`${base}/v1/messages`, { method: 'POST', headers: { 'x-api-key': tokens.gatewayToken, 'x-claude-code-session-id': 'stopped', 'user-agent': 'claude-cli/2.1.332 (external, cli)', 'content-length': Buffer.byteLength(body) } });
    req.on('error', () => {});
    req.end(body);
    await sleep(300);
    shows('thinking', null);
    req.destroy();
    await sleep(200);
    shows('idle', null);
  } finally {
    process.env.CLAUDE_NONSTOP_UPSTREAM = api.url;
    fs.utimesSync(paths.CONFIG, new Date(), new Date());
    slow.closeAllConnections();
    slow.close();
  }
});

// ------------------------------------------------------------ the snapshot

test('the snapshot shows what is left, not what is used, and nothing private', () => {
  const now = Date.now();
  state.recordUsage('a0', { session: { pct: 19, resetsAt: now + 3600000 }, week: { pct: 16, resetsAt: now + 9 * 86400000 }, at: now });
  state.recordUsage('a1', { session: { pct: 90, resetsAt: now - 1000 }, at: now });
  setUpKeysToo();
  const s = live.snapshot();
  const [main, studio, key] = s.lines;
  assert.deepEqual([main.status, main.sessionLeft, main.weekLeft, main.sessionResetsAt], ['active', 81, 84, now + 3600000]);
  assert.deepEqual([studio.status, studio.sessionLeft, studio.sessionResetsAt], ['ready', 100, null], 'a window that has reset since is full again');
  assert.deepEqual([key.sessionLeft, key.weekLeft, key.key], [null, null, true]);
  assert.equal(s.v, 1);
  assert.equal(s.line, 'account:a0');
  assert.equal(s.next, 'account:a1');
  assert.equal(s.automatic, true);
  assert.deepEqual(s.settings.notch, config.DEFAULTS.notch);
  const text = JSON.stringify(s);
  for (const secret of [tokens.gatewayToken, tokens.uiToken, tokens.notchToken, tokens.hookToken, 'sk-ant', 'example.com', 'configDir']) assert.ok(!text.includes(secret), secret);
});
function setUpKeysToo() {
  vault.update((v) => (v.keys = [keys.newEntry(testKey('ok'), 'Backup key', 1)]));
}

test('a line says what is wrong with it: at its limit and when it is back, signed out, or switched off', () => {
  const until = Date.now() + 3600000;
  state.recordAccount('a0', { ok: false, reason: 'usage limit reached: x', until });
  state.recordAccount('a1', { ok: false, reason: 'sign-in refused: revoked' });
  let [a, b] = live.snapshot().lines;
  assert.deepEqual([a.status, a.backAt, a.sessionLeft], ['out', until, 0]);
  assert.equal(b.status, 'signin');
  config.update((c) => (c.accounts[1].enabled = false));
  fs.utimesSync(paths.CONFIG, new Date(), new Date());
  [, b] = live.snapshot().lines;
  assert.equal(b.status, 'off');
  assert.equal(live.snapshot().next, null);
});

test('no internet is a state of its own, below your answer and above everything else, and it is not red', async () => {
  await hook('PreToolUse', { tool_name: 'Edit', tool_input: { file_path: 'a.js' } });
  await link.lost([api.url], 'Anthropic');
  try {
    let s = live.snapshot();
    assert.equal(s.state, 'offline');
    assert.equal(s.connection.text, 'No internet. Waiting to reconnect.');
    await hook('PermissionRequest', { tool_name: 'Bash', tool_input: { command: 'ls' } });
    assert.equal(live.snapshot().state, 'needs');
    s = null;
  } finally {
    link.reached(new URL(api.url).origin);
  }
  assert.deepEqual(live.snapshot().connection, { ok: true });
});

// ------------------------------------------------------------ who may ask for what

test('the notch token opens only what the notch needs', async () => {
  const auth = { authorization: `Bearer ${tokens.notchToken}` };
  const go = (method, url, body) => call(`${base}${url}`, { method, body, headers: auth });
  assert.equal((await go('GET', '/api/notch')).status, 200);
  assert.equal((await go('PATCH', '/api/settings', { notch: { edge: 'left' } })).status, 200);
  assert.equal(config.load().notch.edge, 'left');
  assert.equal((await go('PUT', '/api/pin', { type: 'account', id: 'a1' })).status, 200);
  assert.equal(live.snapshot().automatic, false);
  assert.equal(live.snapshot().line, 'account:a1');
  const other = live.snapshot().next;
  // A pick counts at once, though the last request went somewhere else, until the next one.
  state.setInUse(other);
  assert.equal(live.snapshot().line, other);
  assert.equal((await go('PUT', '/api/pin', { type: 'account', id: 'a1' })).status, 200);
  assert.equal(live.snapshot().line, 'account:a1');
  state.setInUse(other);
  assert.equal(live.snapshot().line, other);
  assert.equal((await go('DELETE', '/api/pin')).status, 200);
  for (const [method, url, body] of [
    ['GET', '/api/state'], ['GET', '/api/chats'], ['POST', '/api/keys', { key: 'x' }], ['GET', '/api/accounts/status'], ['POST', '/api/desktop'],
    ['PATCH', '/api/settings', { cooldownMinutes: 1 }], ['PATCH', '/api/settings', { notch: { on: true }, models: { openai: 'x' } }], ['PATCH', '/api/settings', {}],
    ['DELETE', '/api/accounts/a1'], ['PUT', '/api/order', { order: [] }], ['POST', '/api/connectors', {}], ['GET', '/api/connectors/catalog'], ['DELETE', '/api/cooldowns'],
  ]) assert.equal((await go(method, url, body)).status, 403, `${method} ${url}`);
  assert.equal((await go('GET', '/')).status, 401);
  assert.equal((await go('GET', '/api/events')).status, 403, "the page's stream is not the notch's");
  assert.equal((await call(`${base}/v1/messages`, { method: 'POST', body: message(), headers: { 'x-api-key': tokens.notchToken } })).status, 401);
  assert.equal((await post({}, { token: tokens.notchToken })).status, 401);
  config.update((c) => (c.notch.edge = 'top'));
});

test('the hook token opens /hook and nothing else', async () => {
  const auth = { authorization: `Bearer ${tokens.hookToken}` };
  assert.equal((await hook('Stop')).status, 204);
  for (const url of ['/api/notch', '/api/state', '/api/events?only=notch']) assert.equal((await call(`${base}${url}`, { headers: auth })).status, 403, url);
  assert.equal((await call(`${base}/v1/messages`, { method: 'POST', body: message(), headers: { 'x-api-key': tokens.hookToken } })).status, 401);
  for (const token of ['', 'cn_wrong', tokens.gatewayToken, tokens.uiToken]) assert.equal((await post({}, { token })).status, 401);
  assert.equal((await call(`${base}/hook`, { headers: auth })).status, 404, 'only as a POST');
});

test('notch settings are checked one by one', async () => {
  const go = (body) => call(`${base}/api/settings`, { method: 'PATCH', body, headers: { authorization: `Bearer ${tokens.notchToken}` } });
  for (const bad of [{ notch: { edge: 'middle' } }, { notch: { at: 2 } }, { notch: { on: 'yes' } }, { widget: { look: 'big' } }, { notch: { evil: 1 } }]) assert.equal((await go(bad)).status, 400, JSON.stringify(bad));
  assert.equal((await go({ notch: { at: 0.25, hiddenUntil: Date.now() + 3600000 }, widget: { on: true, look: 'all' } })).status, 200);
  const c = config.load();
  assert.equal(c.notch.at, 0.25);
  assert.equal(c.widget.look, 'all');
  assert.equal(c.widget.click, 'panel', 'the rest stays as it was');
});

test('a link for the app window works once, and for 30 seconds', async () => {
  const link1 = async () => JSON.parse((await call(`${base}/api/app-link`, { method: 'POST', headers: { authorization: `Bearer ${tokens.notchToken}` } })).body).url;
  const open = (url) => call(url.replace(/^http:\/\/[^/]+/, base));
  const url = await link1();
  assert.ok(!url.includes(tokens.uiToken) && !url.includes(tokens.notchToken));
  const r = await open(url);
  assert.equal(r.status, 302);
  assert.match(String(r.headers['set-cookie']), /cn_ui=.*HttpOnly/);
  assert.equal((await open(url)).status, 403, 'used');
  const old = await link1();
  const now = Date.now;
  Date.now = () => now() + 31000;
  try {
    assert.equal((await open(old)).status, 403, 'too old');
  } finally {
    Date.now = now;
  }
  assert.equal((await open(`${base}/auth?l=`)).status, 403);
});

// ------------------------------------------------------------ the stream

test('the live stream sends the snapshot at once, then only real changes, 4 a second at most', async () => {
  const got = [];
  const req = http.get(`${base}/api/events?only=notch&ping=0`, { headers: { authorization: `Bearer ${tokens.notchToken}` } }, (res) => res.on('data', (d) => got.push(...String(d).split('\n\n').filter(Boolean))));
  await sleep(100);
  assert.equal(got.length, 1);
  assert.equal(JSON.parse(got[0].slice(6)).state, 'idle');
  events.notify('usage', { id: 'nothing changed' });
  await sleep(350);
  assert.equal(got.length, 1, 'nothing changed, nothing sent');
  const began = Date.now();
  for (let i = 0; i < 30; i++) {
    await hook('PreToolUse', { tool_name: 'Edit', tool_input: { file_path: `file${i}.js` } });
    await sleep(15);
  }
  await sleep(400);
  const most = 2 + Math.ceil((Date.now() - began) / 250);
  assert.ok(got.length >= 3 && got.length <= most, `${got.length} for 30 changes, ${most} at most`);
  assert.equal(JSON.parse(got.at(-1).slice(6)).sessions[0].detail, 'Editing file29.js', 'the latest one always arrives');
  req.destroy();
});

// ------------------------------------------------------------ quiet

// Starts the real gateway with everything it starts by itself, and counts what it does while
// nothing happens.
test('an idle gateway checks no file on a timer, and does nothing at all', async () => {
  const spy = path.join(root, 'spy.js');
  fs.writeFileSync(spy, `
    const fs = require('fs');
    const seen = { files: [], timers: [] };
    for (const n of ['statSync', 'readFileSync', 'existsSync', 'lstatSync', 'readdirSync', 'watchFile']) {
      const real = fs[n];
      fs[n] = (...a) => { seen.files.push(n + ' ' + String(a[0]).slice(-60)); return real(...a); };
    }
    const every = setInterval;
    global.setInterval = (f, ms, ...a) => { seen.timers.push(ms); return every(f, ms, ...a); };
    process.on('message', (m) => { if (m === 'reset') seen.files = []; process.send(seen); });
  `);
  const port = await freePort();
  const child = spawn(process.execPath, ['-r', spy, BIN, 'serve'], { env: { ...process.env, CLAUDE_NONSTOP_PORT: String(port), CLAUDE_NONSTOP_NO_PORT80: '1', CLAUDE_NONSTOP_NO_STARTUP_CHECK: '0' }, stdio: ['ignore', 'ignore', 'inherit', 'ipc'], windowsHide: true });
  const askSpy = (m) => new Promise((resolve) => { child.once('message', resolve); child.send(m); });
  try {
    for (let i = 0; i < 100; i++) {
      if ((await call(`http://127.0.0.1:${port}/health`).catch(() => null))) break;
      await sleep(100);
    }
    // The notch, connected the way it always is.
    const token = JSON.parse(fs.readFileSync(paths.NOTCH, 'utf8')).token;
    const got = [];
    const req = http.get(`http://127.0.0.1:${port}/api/events?only=notch&ping=0`, { headers: { authorization: `Bearer ${token}` } }, (res) => res.on('data', (d) => got.push(String(d))));
    await sleep(12000); // its first round of checks, 5 to 8 seconds after it started
    await askSpy('reset');
    got.length = 0;
    await sleep(6000);
    const seen = await askSpy('look');
    assert.deepEqual(seen.files, [], 'no file was looked at');
    assert.equal(got.length, 0, 'nothing was sent');
    assert.ok(seen.timers.every((ms) => ms >= 5 * 60000), `no timer shorter than 5 minutes (${seen.timers})`);
    // And it still hears about a change another process makes.
    config.update((c) => (c.notch.edge = 'right'));
    await sleep(700);
    assert.ok(got.some((t) => t.includes('"edge":"right"')), 'told at once when the settings change');
    req.destroy();
  } finally {
    child.kill();
    config.update((c) => (c.notch.edge = 'top'));
  }
});
