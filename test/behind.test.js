'use strict';

// A gateway that the notch program starts, without the notch program: this test says its lines.

const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const path = require('path');
const { spawn } = require('child_process');
const { isolate, BIN } = require('./helpers');

const { root, env } = isolate();
process.env.CLAUDE_NONSTOP_NO_PORT80 = '1';
const config = require('../src/config');

test('sleeping switched off while the gateway starts is noticed', { timeout: 30000 }, async (t) => {
  const port = 21000 + (process.pid % 20000);
  config.update((c) => { c.port = port; c.sleeps = true; c.accounts = [{ ...c.accounts[0], enabled: false }]; c.notch.on = false; });
  // The worst moment: the settings are read already, and the watch on their file isn't there yet.
  const early = path.join(root, 'early.js');
  fs.writeFileSync(early, `const fs = require('fs'), watch = fs.watch; let done = false;
fs.watch = function (...a) {
  if (!done) { done = true; const f = ${JSON.stringify(path.join(env.CLAUDE_NONSTOP_HOME, 'config.json'))}; fs.writeFileSync(f, JSON.stringify({ ...JSON.parse(fs.readFileSync(f, 'utf8')), sleeps: false })); }
  return watch.apply(this, a);
};`);
  const child = spawn(process.execPath, ['-r', early, BIN, 'serve', '--behind'], { env: process.env, stdio: ['pipe', 'pipe', 'ignore'], windowsHide: true });
  t.after(() => child.kill());
  let said = '';
  child.stdout.on('data', (d) => (said += d));
  child.stdin.write(`${JSON.stringify({ ports: [[port, 0]], why: 'request' })}\n`);
  for (let i = 0; i < 100 && !said.includes('let go'); i++) await new Promise((resolve) => setTimeout(resolve, 100));
  assert.equal(config.load().sleeps, false);
  assert.match(said, /^ready \d+ 0$/m);
  assert.match(said, /^let go$/m);
});
