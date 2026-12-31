'use strict';

// `claude-nonstop uninstall --purge` on a copy set up by the installer: nothing of it is left in
// its folder. What it would change on the computer itself (startup entries, PATH, certificates)
// is written down here, not done.

const { test } = require('node:test');
const assert = require('node:assert/strict');
const childProcess = require('child_process');
const fs = require('fs');
const path = require('path');
const { isolate, ROOT } = require('./helpers');

const { env } = isolate();
const home = env.CLAUDE_NONSTOP_HOME;
const ran = [];
const realSync = childProcess.spawnSync;
childProcess.spawnSync = (cmd, args = [], options) => {
  if (path.basename(String(cmd)).startsWith('claude-nonstop-')) return realSync(cmd, args, options);
  ran.push([path.basename(String(cmd)), ...args].join(' '));
  return { status: 0, stdout: '', stderr: '' };
};
childProcess.execFileSync = childProcess.execSync = () => assert.fail('nothing else is run');

test('uninstall --purge leaves nothing in its folder', { timeout: 60000 }, async () => {
  // As the installer leaves it, with everything a used copy has written since.
  const app = path.join(home, 'app');
  for (const dir of ['bin', 'src']) fs.cpSync(path.join(ROOT, dir), path.join(app, dir), { recursive: true });
  fs.copyFileSync(path.join(ROOT, 'package.json'), path.join(app, 'package.json'));
  const files = [...(process.platform === 'win32' ? ['bin/claude-nonstop.cmd'] : []), 'cache/x', 'memory.json', 'wake.json', 'door.json', 'runtime/node/node.txt', 'native/version', 'native/LICENSE', 'app-data/EBWebView/x', 'app.log', 'app-window.json', 'notch.json', 'notch.log', 'imports.json', 'imports-seen.json', 'merges.json', 'claude-version.json', 'clients.json', 'codex.json', 'ssh-tunnels.json', 'gateway.log', 'claude-nonstop.log.1', 'run/1.jsonl', 'bridge/x', 'shims/claude', 'profiles/a/x'];
  for (const f of files) {
    fs.mkdirSync(path.dirname(path.join(home, f)), { recursive: true });
    fs.writeFileSync(path.join(home, f), '{}');
  }
  require(path.join(app, 'src', 'vault')).loadWithTokens();
  const commands = require(path.join(app, 'src', 'commands'));
  const write = process.stdout.write;
  let said = '';
  process.stdout.write = (t) => ((said += t), true);
  try {
    assert.equal(await commands.uninstall(['--purge']), 0);
  } finally {
    process.stdout.write = write;
  }
  assert.match(said, /The claude-nonstop app is removed/);
  // On Windows the folder this very command runs from goes a few seconds after it.
  for (let i = 0; i < 150 && fs.existsSync(home); i++) await new Promise((resolve) => setTimeout(resolve, 100));
  assert.deepEqual(fs.existsSync(home) ? fs.readdirSync(home) : [], []);
  if (process.platform === 'win32') assert.ok(ran.some((r) => /^reg delete .*Run/.test(r)), 'the startup entry goes');
});

test('an installation is recognised when the home folder is a link', () => {
  const root = fs.mkdtempSync(path.join(require('os').tmpdir(), 'cn-link-'));
  const there = path.join(root, 'real');
  fs.cpSync(path.join(ROOT, 'src', 'paths.js'), path.join(there, 'app', 'src', 'paths.js'), { recursive: true });
  fs.mkdirSync(path.join(there, 'app', 'bin'), { recursive: true });
  fs.writeFileSync(path.join(there, 'app', 'bin', 'claude-nonstop.js'), '');
  // A junction needs no special right on Windows.
  fs.symlinkSync(there, path.join(root, 'link'), 'junction');
  const ask = (home, file) => realSync(process.execPath, ['-p', `require(${JSON.stringify(file)}).installed()`], { encoding: 'utf8', env: { ...process.env, CLAUDE_NONSTOP_HOME: home } }).stdout.trim();
  const script = path.join('app', 'src', 'paths.js');
  assert.equal(ask(path.join(root, 'link'), path.join(root, 'link', script)), 'true');
  assert.equal(ask(there, path.join(there, script)), 'true');
  assert.equal(ask(path.join(root, 'link'), path.join(ROOT, 'src', 'paths.js')), 'false', 'a checkout is none');
  fs.rmSync(path.join(root, 'link'));
  fs.rmSync(root, { recursive: true, force: true });
});
