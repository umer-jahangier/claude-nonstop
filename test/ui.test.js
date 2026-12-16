'use strict';

const { test, before, after } = require('node:test');
const http = require('http');
const assert = require('node:assert/strict');
const { isolate, installFakeClaude, startFakeApi, testKey, call } = require('./helpers');

const { root } = isolate();
process.env.CLAUDE_NONSTOP_CLAUDE = installFakeClaude(root);
const vault = require('../src/vault');
const { createServer, createContext } = require('../src/server');

let api;
let server;
let base;
let cookie;

const apiCall = (method, path, body, extra = {}) => call(`${base}${path}`, { method, body, headers: { cookie, 'x-claude-nonstop': '1', ...extra } });

before(async () => {
  api = await startFakeApi();
  process.env.CLAUDE_NONSTOP_UPSTREAM = api.url;
  server = createServer(createContext());
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  base = `http://127.0.0.1:${server.address().port}`;
});

after(async () => {
  server.closeAllConnections();
  await new Promise((resolve) => server.close(resolve));
  await api.close();
});

test('the page needs the one-time link', async () => {
  const page = await call(`${base}/`);
  assert.equal(page.status, 401);
  const wrong = await call(`${base}/auth?t=cn_wrong`);
  assert.equal(wrong.status, 403);
  const { uiToken } = vault.loadWithTokens();
  const ok = await call(`${base}/auth?t=${uiToken}`);
  assert.equal(ok.status, 302);
  assert.match(ok.headers['set-cookie'][0], /HttpOnly; SameSite=Strict/);
  cookie = ok.headers['set-cookie'][0].split(';')[0];
  const signedIn = await call(`${base}/`, { headers: { cookie } });
  assert.equal(signedIn.status, 200);
  assert.match(signedIn.headers['content-security-policy'], /default-src 'none'/);
  assert.match(signedIn.body, /claude-nonstop/);
});

test('the API refuses calls without the cookie, the header, or from another origin', async () => {
  assert.equal((await call(`${base}/api/state`, { headers: { 'x-claude-nonstop': '1' } })).status, 403);
  assert.equal((await call(`${base}/api/state`, { headers: { cookie } })).status, 403);
  assert.equal((await apiCall('GET', '/api/state', undefined, { origin: 'https://evil.example' })).status, 403);
  assert.equal((await apiCall('GET', '/api/state')).status, 200);
});

test('adding a key tests it and never sends the full key back', async () => {
  const r = await apiCall('POST', '/api/keys', { key: testKey('ok'), label: 'Personal' });
  assert.equal(r.status, 200, r.body);
  assert.equal(JSON.parse(r.body).check.verdict, 'ok');
  await apiCall('POST', '/api/keys', { key: testKey('credit'), label: 'Team' });
  const state = await apiCall('GET', '/api/state');
  assert.ok(!state.body.includes(testKey('ok')), 'state leaks a full key');
  const s = JSON.parse(state.body);
  assert.deepEqual(s.keys.map((k) => k.label), ['Personal', 'Team']);
  assert.equal(s.keys[1].lastCheck.verdict, 'used-up');
  assert.equal(s.keys[1].coolingDown, true);
});

test('refuses duplicates, subscription tokens and things that are not keys', async () => {
  assert.equal((await apiCall('POST', '/api/keys', { key: testKey('ok') })).status, 409);
  const oauth = await apiCall('POST', '/api/keys', { key: 'sk-ant-oat01-abcdefghijklmnopqrstuvwxyz0123' });
  assert.equal(oauth.status, 400);
  assert.match(JSON.parse(oauth.body).error, /subscription/);
  assert.equal((await apiCall('POST', '/api/keys', { key: 'nope' })).status, 400);
});

test('reorders, pauses, renames and removes keys, mixing them with accounts', async () => {
  let s = JSON.parse((await apiCall('GET', '/api/state')).body);
  const [personal, team] = s.keys;
  assert.deepEqual(s.order, ['account:default', `key:${personal.id}`, `key:${team.id}`]);
  await apiCall('POST', `/api/keys/${team.id}/move`, { direction: 'up' });
  await apiCall('POST', `/api/keys/${team.id}/move`, { direction: 'up' });
  await apiCall('PATCH', `/api/keys/${team.id}`, { label: 'Team budget' });
  s = JSON.parse((await apiCall('GET', '/api/state')).body);
  assert.deepEqual(s.order, [`key:${team.id}`, 'account:default', `key:${personal.id}`], 'a key can go before an account');
  assert.equal(s.keys.find((k) => k.id === team.id).label, 'Team budget');

  const reversed = [...s.order].reverse();
  assert.equal((await apiCall('PUT', '/api/order', { order: reversed })).status, 200);
  assert.equal((await apiCall('PUT', '/api/order', { order: reversed.slice(1) })).status, 409, 'an order missing a line is refused');
  s = JSON.parse((await apiCall('GET', '/api/state')).body);
  assert.deepEqual(s.order, reversed);

  assert.equal((await apiCall('PATCH', `/api/keys/${personal.id}`, { enabled: false })).status, 200);
  s = JSON.parse((await apiCall('GET', '/api/state')).body);
  assert.equal(s.keys.find((k) => k.id === personal.id).enabled, false, 'paused, but still saved');
  assert.equal(s.order.length, 3);
  await apiCall('PATCH', `/api/keys/${personal.id}`, { enabled: true });

  await apiCall('DELETE', `/api/keys/${team.id}`);
  s = JSON.parse((await apiCall('GET', '/api/state')).body);
  assert.deepEqual(s.keys.map((k) => k.label), ['Personal']);
  assert.deepEqual(s.order, [`key:${personal.id}`, 'account:default']);
});

test('adds an account, signs it in through Claude Code, and reports its status', async () => {
  const r = await apiCall('POST', '/api/accounts', { label: 'Work' });
  assert.equal(r.status, 200, r.body);
  const { id, job } = JSON.parse(r.body);
  let view;
  for (let i = 0; i < 150; i++) {
    view = JSON.parse((await apiCall('GET', `/api/jobs/${job}`)).body);
    if (view.done) break;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  assert.equal(view.done, true);
  assert.equal(view.ok, true);
  // Signing in is followed by a usage check without anyone asking for one.
  let work;
  for (let i = 0; i < 150; i++) {
    const s = JSON.parse((await apiCall('GET', '/api/state')).body);
    work = s.accounts.find((a) => a.id === id);
    if (work.lastCheck && !s.checking.includes(id)) break;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  assert.equal(work.lastCheck.ok, true, 'checked by itself after signing in');
  const statuses = JSON.parse((await apiCall('GET', '/api/accounts/status')).body);
  assert.equal(statuses[id].loggedIn, true);
  const check = JSON.parse((await apiCall('POST', `/api/accounts/${id}/check`)).body);
  assert.equal(check.ok, true);
  await apiCall('PATCH', `/api/accounts/${id}`, { enabled: false });
  const s = JSON.parse((await apiCall('GET', '/api/state')).body);
  assert.deepEqual(s.accounts.map((a) => [a.label, a.enabled]), [['Main account', true], ['Work', false]]);
  assert.equal((await apiCall('DELETE', '/api/accounts/default')).status, 400);
  assert.equal((await apiCall('DELETE', `/api/accounts/${id}`)).status, 200);
});

test('validates timing settings', async () => {
  assert.equal((await apiCall('PATCH', '/api/settings', { cooldownMinutes: 0 })).status, 400);
  assert.equal((await apiCall('PATCH', '/api/settings', { cooldownMinutes: 45 })).status, 200);
  assert.equal(JSON.parse((await apiCall('GET', '/api/state')).body).settings.cooldownMinutes, 45);
});

test('adds and removes desktop connectors, and puts them in the app settings', async () => {
  assert.equal((await apiCall('POST', '/api/connectors', { name: 'Docs', url: 'http://example.com/mcp', oauth: true })).status, 400);
  assert.equal((await apiCall('POST', '/api/connectors', { name: 'Docs', url: 'https://example.com/mcp', oauth: true })).status, 200);
  let s = JSON.parse((await apiCall('GET', '/api/state')).body);
  assert.deepEqual(s.settings.desktopConnectors, [{ name: 'Docs', transport: 'http', url: 'https://example.com/mcp', oauth: true, auth: 'oauth', signIn: 'needs-sign-in' }]);
  const r = JSON.parse((await apiCall('POST', '/api/desktop')).body);
  assert.match(JSON.parse(r.settings.managedMcpServers)[0].url, /\/mcp\/Docs$/);
  assert.equal((await apiCall('DELETE', `/api/connectors/${encodeURIComponent('docs')}`)).status, 200);
  s = JSON.parse((await apiCall('GET', '/api/state')).body);
  assert.deepEqual(s.settings.desktopConnectors, []);
});

const config0 = () => require('../src/config').load();

test('a token connector goes through the gateway: its token is added, and results the app would reject are fixed', async () => {
  const http = require('http');
  const seen = [];
  const result = { content: [{ type: 'text', text: '[{"name":"v1"}]' }], structuredContent: [{ name: 'v1' }] };
  const upstream = http.createServer((req, res) => {
    let body = '';
    req.on('data', (c) => (body += c));
    req.on('end', () => {
      seen.push({ auth: req.headers.authorization, session: req.headers['mcp-session-id'], body });
      const msg = JSON.parse(body);
      const answer = JSON.stringify({ jsonrpc: '2.0', id: msg.id, result });
      if (msg.id === 1) {
        res.writeHead(200, { 'content-type': 'text/event-stream', 'mcp-session-id': 'sess-1' });
        res.end(`event: message\ndata: ${answer}\n\n`);
      } else {
        res.writeHead(200, { 'content-type': 'application/json' });
        res.end(answer);
      }
    });
  });
  await new Promise((r) => upstream.listen(0, '127.0.0.1', r));
  const config = require('../src/config');
  config.update((c) => (c.desktopConnectors = [{ name: 'Fake Hub', transport: 'http', url: `http://127.0.0.1:${upstream.address().port}/mcp`, auth: 'token' }]));
  vault.update((v) => (v.connectorTokens['fake hub'] = 'secret-upstream-token'));
  try {
    const url = `${base}/mcp/${encodeURIComponent('Fake Hub')}`;
    const post = (id, auth, extra = {}) => fetch(url, { method: 'POST', headers: { authorization: auth, 'content-type': 'application/json', accept: 'application/json, text/event-stream', ...extra }, body: JSON.stringify({ jsonrpc: '2.0', id, method: 'tools/call', params: { name: 'list_tags' } }) });
    assert.equal((await post(1, 'Bearer wrong')).status, 401);
    const gw = `Bearer ${vault.loadWithTokens().gatewayToken}`;
    let r = await post(1, gw);
    assert.equal(r.status, 200);
    assert.equal(r.headers.get('mcp-session-id'), 'sess-1');
    const data = (await r.text()).split('\n').find((l) => l.startsWith('data:'));
    let msg = JSON.parse(data.slice(5));
    assert.equal(msg.result.structuredContent, undefined, 'an array structuredContent is dropped from a stream');
    assert.equal(msg.result.content[0].text, '[{"name":"v1"}]');
    r = await post(2, gw, { 'mcp-session-id': 'sess-1' });
    msg = await r.json();
    assert.equal(msg.result.structuredContent, undefined, 'and from a JSON answer');
    assert.equal(seen[0].auth, 'Bearer secret-upstream-token', 'the connector token is swapped in');
    assert.equal(seen[1].session, 'sess-1');
    assert.equal((await fetch(`${base}/mcp/Nope`, { method: 'POST', headers: { authorization: gw } })).status, 404);
    // An object structuredContent passes untouched.
    assert.equal(require('../src/mcpproxy').fixJson('{"result":{"structuredContent":{"a":1}}}', 'x'), '{"result":{"structuredContent":{"a":1}}}');
  } finally {
    config.update((c) => (c.desktopConnectors = []));
    upstream.close();
  }
});

test('the connector catalog adds with one click, and GitHub signs in with a token the app asks claude-nonstop for', async () => {
  process.env.CLAUDE_NONSTOP_GH_TOKEN = '';
  try {
    const cat = JSON.parse((await apiCall('GET', '/api/connectors/catalog')).body);
    assert.ok(cat.connectors.length > 300);
    assert.deepEqual(cat.connectors.slice(0, 2).map((c) => c.slug), ['chrome', 'github']);
    assert.equal(cat.gh, false);
    const linear = cat.connectors.find((c) => c.name === 'Linear');
    assert.equal((await apiCall('POST', '/api/connectors', { slug: linear.slug })).status, 200);

    // No GitHub CLI sign-in and no token: the page is asked for one.
    let r = await apiCall('POST', '/api/connectors', { slug: 'github' });
    assert.equal(r.status, 400);
    assert.equal(JSON.parse(r.body).needsToken, true);
    r = await apiCall('POST', '/api/connectors', { slug: 'github', token: 'github_pat_TESTTOKEN0123456789' });
    assert.equal(r.status, 200);
    const app = JSON.parse(JSON.parse((await apiCall('POST', '/api/desktop')).body).settings.managedMcpServers);
    const gh = app.find((e) => e.name === 'GitHub');
    assert.match(gh.url, /^http:\/\/127\.0\.0\.1:\d+\/mcp\/GitHub$/, 'GitHub is reached through the gateway');
    assert.equal(gh.oauth, undefined, 'GitHub has no app self-registration: no oauth');
    assert.deepEqual(gh.headersHelperArgs.slice(1), ['connectors', 'headers', '--via-gateway', 'GitHub']);
    assert.ok(require('path').isAbsolute(gh.headersHelper));
    assert.ok(!JSON.stringify(app).includes('TESTTOKEN'), 'the token stays out of the app settings');
    assert.deepEqual(require('../src/connectorcatalog').headers('github', { viaGateway: true }), { Authorization: `Bearer ${vault.loadWithTokens().gatewayToken}` }, 'the app gets the gateway token, not GitHub\'s');
    assert.deepEqual(require('../src/connectorcatalog').headers('github'), { Authorization: 'Bearer github_pat_TESTTOKEN0123456789' }, 'an older profile pointing at GitHub itself still gets GitHub\'s token');
    assert.equal(require('../src/connectorcatalog').tokenFor(config0().desktopConnectors.find((e) => e.name === 'GitHub'), vault.load()), 'github_pat_TESTTOKEN0123456789');
    assert.match(app.find((e) => e.name === 'Linear').url, /\/mcp\/Linear$/, 'Linear signs in through the gateway');

    // With a GitHub CLI sign-in, nothing needs pasting.
    process.env.CLAUDE_NONSTOP_GH_TOKEN = 'gho_FROMTHEGITHUBCLI0123456';
    await apiCall('DELETE', '/api/connectors/GitHub');
    assert.equal((await apiCall('POST', '/api/connectors', { slug: 'github' })).status, 200);
    assert.equal(require('../src/connectorcatalog').tokenFor(config0().desktopConnectors.find((e) => e.name === 'GitHub'), vault.load()), 'gho_FROMTHEGITHUBCLI0123456');

    // An entry added before (GitHub as plain OAuth, which can't work) is handed over with a token too.
    const config = require('../src/config');
    config.update((c) => (c.desktopConnectors = [{ name: 'Github', transport: 'http', url: 'https://api.githubcopilot.com/mcp/', oauth: true }]));
    const old = JSON.parse(JSON.parse((await apiCall('POST', '/api/desktop')).body).settings.managedMcpServers)[0];
    assert.equal(old.oauth, undefined);
    assert.ok(old.headersHelper);
    config.update((c) => (c.desktopConnectors = []));
  } finally {
    delete process.env.CLAUDE_NONSTOP_GH_TOKEN;
  }
});

test('writes the desktop app file with the gateway address and token', async () => {
  const r = JSON.parse((await apiCall('POST', '/api/desktop')).body);
  assert.equal(r.settings.inferenceProvider, 'gateway');
  assert.match(r.settings.inferenceGatewayBaseUrl, /^http:\/\/127\.0\.0\.1:\d+$/);
  assert.equal(r.settings.inferenceGatewayApiKey, vault.loadWithTokens().gatewayToken);
});

test('the live stream needs the cookie', async () => {
  assert.equal((await call(`${base}/api/events`)).status, 403);
});

test('plugging the rope into a line pins it, and the live stream reports it', async () => {
  const s = JSON.parse((await apiCall('GET', '/api/state')).body);
  const key = s.keys[0];
  const chunks = [];
  const req = await new Promise((resolve) => {
    const r = http.get(`${base}/api/events`, { headers: { cookie } }, (res) => {
      assert.equal(res.headers['content-type'], 'text/event-stream; charset=utf-8');
      res.setEncoding('utf8');
      res.on('data', (d) => chunks.push(d));
      resolve(r);
    });
  });
  try {
    assert.equal((await apiCall('PUT', '/api/pin', { type: 'key', id: key.id })).status, 200);
    assert.deepEqual(JSON.parse((await apiCall('GET', '/api/state')).body).pinned, { type: 'key', id: key.id });
    assert.equal((await apiCall('PUT', '/api/pin', { type: 'key', id: 'missing' })).status, 404);
    assert.equal((await apiCall('PUT', '/api/pin', { type: 'nonsense', id: key.id })).status, 400);
    assert.equal((await apiCall('DELETE', '/api/pin')).status, 200);
    assert.equal(JSON.parse((await apiCall('GET', '/api/state')).body).pinned, null);
    await new Promise((resolve) => setTimeout(resolve, 100));
    const events = chunks.join('').split('\n\n').filter((x) => x.startsWith('data: ')).map((x) => JSON.parse(x.slice(6)));
    assert.deepEqual(events.filter((e) => e.type === 'pin').map((e) => e.pinType), ['key', null]);
  } finally {
    req.destroy();
  }
});
