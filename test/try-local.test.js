'use strict';

// scripts/try-local.js: another version in place of the installed one, and back.

const { test, after } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const path = require('path');
const { spawnSync } = require('child_process');
const http = require('http');
const { isolate, ROOT } = require('./helpers');

const { env } = isolate();
const home = env.CLAUDE_NONSTOP_HOME;
const port = 23000 + (process.pid % 20000);
Object.assign(process.env, { CLAUDE_NONSTOP_NO_PORT80: '1', CLAUDE_NONSTOP_DESKTOP_MANAGED: '0' });
const run = (...args) => spawnSync(process.execPath, [path.join(ROOT, 'scripts', 'try-local.js'), ...args], { encoding: 'utf8', env: process.env });
const pid = () => JSON.parse(fs.readFileSync(path.join(home, 'server.json'), 'utf8')).pid;
// A connection of its own each time: the gateway that answered before is gone.
const version = () =>
  new Promise((resolve, reject) => {
    http.get({ host: '127.0.0.1', port, path: '/health', agent: false }, (res) => {
      let body = '';
      res.on('data', (d) => (body += d)).on('end', () => resolve(JSON.parse(body).version));
    }).on('error', reject);
  });
after(() => {
  try {
    process.kill(pid());
  } catch {}
});

test('this version takes the place of the installed one, and gives it back', { timeout: 120000 }, async () => {
  assert.equal(run('on').status, 1, 'nothing is installed yet');
  for (const f of ['bin', 'src', 'README.md', 'LICENSE']) fs.cpSync(path.join(ROOT, f), path.join(home, 'app', f), { recursive: true });
  fs.writeFileSync(path.join(home, 'app', 'package.json'), JSON.stringify({ ...require('../package.json'), version: '1.0.0' }));
  fs.writeFileSync(path.join(home, 'config.json'), JSON.stringify({ port, cooldownMinutes: 7 }));
  const programs = path.join(home, '..', 'programs');
  fs.mkdirSync(programs);
  fs.writeFileSync(path.join(programs, 'claude-nonstop-other.txt'), 'x');

  const there = run('on', '--native', programs);
  assert.equal(there.status, 0, there.stderr);
  assert.match(there.stdout, /This version is running now, with the notch and the app window/);
  assert.equal(await version(), require('../package.json').version);
  assert.match(run('status').stdout, /The installed one \(1\.0\.0\) is kept/);
  assert.ok(fs.existsSync(path.join(home, 'native', 'claude-nonstop-other.txt')));
  // Twice is fine: it's how a newer build is tried.
  const first = pid();
  assert.equal(run('on', '--native', programs).status, 0);
  assert.notEqual(pid(), first);
  fs.writeFileSync(path.join(home, 'config.json'), JSON.stringify({ port, cooldownMinutes: 99 }));

  const back = run('off');
  assert.equal(back.status, 0, back.stderr);
  assert.match(back.stdout, /Back on the installed version 1\.0\.0/);
  assert.equal(await version(), '1.0.0');
  assert.equal(JSON.parse(fs.readFileSync(path.join(home, 'config.json'), 'utf8')).cooldownMinutes, 7);
  for (const f of ['native', 'app.before', 'config.before.json']) assert.equal(fs.existsSync(path.join(home, f)), false, f);
  assert.equal(run('off').status, 1);
});
