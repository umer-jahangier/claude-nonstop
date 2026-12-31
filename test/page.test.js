'use strict';

// What the page's newer screens ask of the gateway: its fonts, the chats that are only in the
// cloud, starting at login, the plain claude command, and updates.

const { test, before, after } = require('node:test');
const assert = require('node:assert/strict');
const childProcess = require('child_process');
const fs = require('fs');
const path = require('path');
const { isolate, startFakeApi, call } = require('./helpers');

const { root } = isolate();

// Nothing here may touch this computer's startup entries, PATH or shell files: what would be
// run is written down instead.
const ran = [];
const real = childProcess.spawnSync;
childProcess.spawnSync = (cmd, args = [], options) => {
  if (['reg', 'systemctl', 'launchctl', 'powershell', 'powershell.exe'].includes(path.basename(String(cmd)))) {
    ran.push([path.basename(cmd), ...args]);
    return { status: 0, stdout: '', stderr: '' };
  }
  return real(cmd, args, options);
};
const started = [];
const realSpawn = childProcess.spawn;
childProcess.spawn = (cmd, args = [], options) => {
  started.push([cmd, ...args]);
  return realSpawn(process.execPath, ['-e', ''], options);
};

const config = require('../src/config');
const vault = require('../src/vault');
const cloud = require('../src/cloudsessions');
const shell = require('../src/shell');
const update = require('../src/update');
const { createServer, createContext } = require('../src/server');

let api;
let server;
let base;
let cookie;
const ask = async (method, where, body) => {
  const r = await call(`${base}${where}`, { method, body, headers: { cookie, 'x-claude-nonstop': '1' } });
  return { status: r.status, body: JSON.parse(r.body) };
};
const until = async (what) => {
  for (let i = 0; i < 300 && !(await what()); i++) await new Promise((r) => setTimeout(r, 10));
};

before(async () => {
  api = await startFakeApi();
  process.env.CLAUDE_NONSTOP_UPSTREAM = api.url;
  server = createServer(createContext());
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  base = `http://127.0.0.1:${server.address().port}`;
  const ok = await call(`${base}/auth?t=${vault.loadWithTokens().uiToken}`);
  cookie = ok.headers['set-cookie'][0].split(';')[0];
});
after(async () => {
  server.closeAllConnections();
  await new Promise((resolve) => server.close(resolve));
  await api.close();
});

test('the page brings its own font, and may load nothing from anywhere else', async () => {
  for (const name of ['archivo.woff2', 'archivo-ext.woff2']) {
    const r = await call(`${base}/fonts/${name}`);
    assert.equal(r.status, 200);
    assert.equal(r.headers['content-type'], 'font/woff2');
  }
  for (const name of ['OFL.txt', '..%2Findex.html', '../index.html', 'x']) assert.notEqual((await call(`${base}/fonts/${name}`)).status, 200);
  const page = await call(`${base}/`, { headers: { cookie } });
  assert.match(page.headers['content-security-policy'], /default-src 'none'.*connect-src 'self'; font-src 'self'; img-src data:;/);
  // Links may lead out. Nothing the page itself loads may.
  const outside = page.body.match(/(?:src|url\(|@import|fetch\()\s*=?\s*["'(]?\s*https?:\/\/[^\s"')]+/g) || [];
  assert.deepEqual(outside, []);
});

test('cloud chats are listed per account, and one account in trouble does not hide the others', async () => {
  config.update((c) => {
    c.accounts = [
      { id: 'a', label: 'Work', kind: 'profile', configDir: path.join(root, 'a'), enabled: true },
      { id: 'b', label: 'Studio', kind: 'profile', configDir: path.join(root, 'b'), enabled: true },
      { id: 'c', label: 'Paused', kind: 'profile', configDir: path.join(root, 'c'), enabled: false },
      { id: 'g', label: 'Google', kind: 'gemini', enabled: true },
    ];
  });
  const real = cloud.waiting;
  cloud.waiting = async (a) => {
    if (a.id === 'b') throw Object.assign(new Error('Studio: getaddrinfo ENOTFOUND api.anthropic.com'), { offline: true });
    return [{ id: 's1', title: 'Plan the move', updatedAt: '2026-12-29T10:00:00Z', repo: 'api-server', again: false }];
  };
  const { status, body } = await ask('GET', '/api/cloud-chats');
  cloud.waiting = real;
  assert.equal(status, 200);
  assert.deepEqual(body.chats, [{ id: 's1', title: 'Plan the move', updatedAt: '2026-12-29T10:00:00Z', repo: 'api-server', again: false, account: 'a', accountLabel: 'Work' }]);
  assert.deepEqual(body.accounts.map((a) => a.label), ['Work', 'Studio'], 'only those that are switched on and keep chats in a cloud');
  assert.ok(body.accounts[1].error && !/ENOTFOUND|getaddrinfo/.test(body.accounts[1].error), body.accounts[1].error);
});

test('single chats are brought one after the other, also when more are asked for meanwhile', async () => {
  const asked = [];
  const real = cloud.importAny;
  let open;
  const gate = new Promise((r) => (open = r));
  cloud.importAny = async (a, { ids }) => {
    asked.push(ids);
    if (asked.length === 1) await gate;
    return (ids || ['rest']).map((id) => ({ id, title: id, outcome: 'imported', file: path.join(process.env.CLAUDE_CONFIG_DIR || path.join(root, '.claude'), 'projects', 'folder', `${id}.jsonl`) }));
  };
  config.update((c) => (c.openDesktopImport = false));
  await ask('POST', '/api/accounts/a/import', { ids: ['one'] });
  await ask('POST', '/api/accounts/a/import', { ids: ['two'] });
  const v = (await ask('POST', '/api/accounts/a/import', { ids: ['three'] })).body;
  assert.equal(v.done, false);
  open();
  let view;
  await until(async () => (view = (await ask('GET', '/api/accounts/a/import')).body).done);
  cloud.importAny = real;
  assert.deepEqual(asked, [['one'], ['two', 'three']]);
  assert.deepEqual([view.counts.imported, Object.keys(view.chats)], [3, ['one', 'two', 'three']]);
  assert.match(view.chats.two, /folder\/two\.jsonl$/, 'the name it has among the chats on this computer');
});

test('starting at login is switched for the next login, and the running gateway is left alone', async () => {
  ran.length = started.length = 0;
  let r = await ask('PUT', '/api/service', { on: true });
  assert.equal(r.status, 200, JSON.stringify(r.body));
  if (process.platform === 'win32') {
    assert.deepEqual(ran[0].slice(0, 5), ['reg', 'add', 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run', '/v', 'claude-nonstop']);
    assert.ok(fs.existsSync(path.join(process.env.CLAUDE_NONSTOP_HOME, 'start-gateway.vbs')));
  }
  assert.ok(!ran.some((c) => ['start', '--now', 'bootstrap', 'bootout', 'load'].some((x) => c.includes(x))), JSON.stringify(ran));
  assert.deepEqual(started, [], 'no second gateway');
  r = await ask('PUT', '/api/service', { on: false });
  assert.equal(r.status, 200);
  assert.ok(!ran.some((c) => c.includes('--now') || c.includes('bootout')), JSON.stringify(ran));
  assert.equal((await ask('GET', '/api/state')).status, 200, 'still here');
});

test('the plain claude command is switched the way the command does it', async () => {
  const calls = [];
  const [install, uninstall] = [shell.install, shell.uninstall];
  shell.install = (o) => calls.push(['on', o]);
  shell.uninstall = () => calls.push(['off']);
  await ask('PUT', '/api/shell', { on: true });
  await ask('PUT', '/api/shell', { on: false });
  Object.assign(shell, { install, uninstall });
  assert.deepEqual(calls.map((c) => c[0]), ['on', 'off']);
});

test('checking for an update says how it went, and a new version is started after the answer', async () => {
  const r = await ask('POST', '/api/update');
  assert.equal(r.status, 200);
  assert.equal(r.body.updated, false);
  assert.match(r.body.note, /npm install/, "this copy isn't the installer's");
  assert.equal(typeof update.checkNow, 'function');
});

// ------------------------------------------------------------ the page's own source

const source = fs.readFileSync(path.join(__dirname, '..', 'src', 'ui', 'index.html'), 'utf8').replace(/\r\n/g, '\n');
const script = source.slice(source.lastIndexOf('<script>') + 8, source.lastIndexOf('</script>'));

test('the page is black, white and orange: no green, red or blue anywhere', () => {
  const found = new Set();
  const look = (name, r, g, b) => {
    const [max, min] = [Math.max(r, g, b), Math.min(r, g, b)];
    if (max - min < 16) return; // black, white, or a grey nobody would call a colour
    const hue = max === r ? 60 * (((g - b) / (max - min) + 6) % 6) : max === g ? 60 * ((b - r) / (max - min) + 2) : 60 * ((r - g) / (max - min) + 4);
    if (hue < 8 || hue > 46) found.add(`${name} (hue ${Math.round(hue)})`);
  };
  for (const [name, hex] of source.replace(/const LAND = '[^']*'/, '').matchAll(/#([0-9a-f]{6}|[0-9a-f]{3})\b(?![\w-])/gi)) {
    const full = hex.length === 3 ? [...hex].map((c) => c + c).join('') : hex;
    look(name, ...[0, 2, 4].map((i) => parseInt(full.slice(i, i + 2), 16)));
  }
  for (const [name, r, g, b] of source.matchAll(/rgba?\(\s*(\d+)[\s,]+(\d+)[\s,]+(\d+)/g)) look(name, Number(r), Number(g), Number(b));
  for (const [name, r, g, b] of source.matchAll(/--globe-[a-z]+: (\d+) (\d+) (\d+);/g)) look(name, Number(r), Number(g), Number(b));
  for (const [name] of source.matchAll(/\b(?:color|background|fill|stroke): ?(?:red|green|blue|lime|navy|teal|purple|crimson)\b/g)) found.add(name);
  assert.deepEqual([...found], []);
});

test('the script is sound, and everything it reaches for is there', () => {
  assert.doesNotThrow(() => new (require('vm').Script)(script));
  const ids = new Set([...source.matchAll(/\bid="([\w-]+)"/g)].map((m) => m[1]));
  // Those whose ids are put together from parts.
  for (const part of ['notch', 'widget']) ids.add(`${part}-card`);
  const missing = [...new Set([...script.matchAll(/\$\('#([\w-]+)['\s\]]/g)].map((m) => m[1]))].filter((id) => !ids.has(id) && !source.includes(`'${id}'`));
  assert.deepEqual(missing, []);
  const icons = [...new Set([...script.matchAll(/icon\('([\w-]+)'\)/g), ...source.matchAll(/href="#i-([\w-]+)"/g)].map((m) => m[1]))].filter((i) => !source.includes(`id="i-${i}"`));
  assert.deepEqual(icons, []);
});

test('every button does something', () => {
  const actions = script.slice(script.indexOf('const actions = {'));
  const known = new Set([...actions.matchAll(/^ {2}'?([\w-]+)'?: /gm)].map((m) => m[1]));
  const asked = new Set([...source.matchAll(/data-act="([\w-]+)"/g), ...script.matchAll(/act: '([\w-]+)'/g)].map((m) => m[1]));
  for (const type of ['account', 'key']) for (const act of ['toggle', 'move', 'remove']) asked.add(`${act}-${type}`);
  assert.deepEqual([...asked].filter((a) => !known.has(a)), []);
});
