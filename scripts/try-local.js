#!/usr/bin/env node
'use strict';

// Tries this folder's version in place of the installed one, and goes back again:
//
//   node scripts/try-local.js on       uses this version, with your accounts, keys and settings
//   node scripts/try-local.js off      the installed version again, exactly as it was
//   node scripts/try-local.js status
//
// The installed app is kept beside it as app.before, and your settings as config.before.json. The
// startup entry, PATH and your keys stay as they are. The notch and the app window come from
// native/dist (or --native <folder>); without them, only the page and the gateway are new.
//
// The gateway restarts: a reply that's being written at that moment is cut off, and Claude Code
// asks again by itself.

const fs = require('fs');
const os = require('os');
const path = require('path');
const { spawnSync } = require('child_process');

const HERE = path.join(__dirname, '..');
const HOME = process.env.CLAUDE_NONSTOP_HOME || path.join(os.homedir(), '.claude-nonstop');
const APP = path.join(HOME, 'app');
const BEFORE = path.join(HOME, 'app.before');
const CONFIG = path.join(HOME, 'config.json');
const CONFIG_BEFORE = path.join(HOME, 'config.before.json');
const FILES = ['bin', 'src', 'package.json', 'README.md', 'LICENSE'];

const say = (text) => process.stdout.write(`${text}\n`);
const fail = (text) => {
  process.stderr.write(`try-local: ${text}\n`);
  process.exit(1);
};
// The Node.js claude-nonstop brought along, as the installed command uses it.
const own = path.join(HOME, 'runtime', 'node', process.platform === 'win32' ? 'node.exe' : path.join('bin', 'node'));
const NODE = fs.existsSync(own) ? own : process.execPath;
// Runs a line of code with the app that's in place now.
const inApp = (code) => {
  const r = spawnSync(NODE, ['-e', `const at=(f)=>require(${JSON.stringify(path.join(APP, 'src'))}+'/'+f);(async()=>{${code}})().catch((e)=>{console.error(e.message);process.exit(1)})`], { encoding: 'utf8', windowsHide: true, env: { ...process.env, CLAUDE_NONSTOP_HOME: HOME } });
  if (r.status !== 0) say(`! ${(r.stderr || '').trim().split('\n').pop()}`);
  return (r.stdout || '').trim();
};
const versionOf = (dir) => {
  try {
    return JSON.parse(fs.readFileSync(path.join(dir, 'package.json'), 'utf8')).version;
  } catch {
    return null;
  }
};

function rename(from, to) {
  for (let i = 0; ; i++) {
    try {
      return fs.renameSync(from, to);
    } catch (err) {
      // Windows needs a moment after a program in there has ended.
      if (i >= 50 || !['EPERM', 'EACCES', 'EBUSY'].includes(err.code)) throw err;
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 100);
    }
  }
}

const stop = () => inApp("at('service').stopRunning()");
const start = () => {
  inApp("at('service').startDetached()");
  const ok = inApp("const c=at('config').load();for(let i=0;i<150;i++){const r=await at('http').request('http://127.0.0.1:'+c.port+'/health',{timeoutMs:2000});if(r.status===200)return console.log('yes');await new Promise((z)=>setTimeout(z,100))}");
  if (ok !== 'yes') fail(`the gateway doesn't answer. ${path.join(HOME, 'gateway.log')} says why. To go back: node scripts/try-local.js off`);
};

function on(args) {
  if (!fs.existsSync(path.join(APP, 'bin', 'claude-nonstop.js'))) fail(`no claude-nonstop set up by its installer in ${HOME}`);
  const at = args.indexOf('--native');
  const native = at >= 0 ? path.resolve(args[at + 1] || '') : path.join(HERE, 'native', 'dist');
  stop();
  if (!fs.existsSync(BEFORE)) {
    rename(APP, BEFORE);
    if (fs.existsSync(CONFIG)) fs.copyFileSync(CONFIG, CONFIG_BEFORE);
  }
  fs.rmSync(APP, { recursive: true, force: true });
  for (const f of FILES) fs.cpSync(path.join(HERE, f), path.join(APP, f), { recursive: true });
  const place = path.join(HOME, 'native');
  if (fs.existsSync(native)) {
    fs.mkdirSync(place, { recursive: true });
    for (const f of fs.readdirSync(native)) if (/^(claude-nonstop|WebView2Loader)/.test(f) && !/\.(d|pdb|tar\.gz)$/.test(f)) fs.cpSync(path.join(native, f), path.join(place, f), { recursive: true, force: true });
    fs.writeFileSync(path.join(place, 'version'), `${versionOf(HERE)}\n`);
    inApp("at('native').menuEntry(true)");
  }
  start();
  say(`This version is running now${fs.existsSync(native) ? ', with the notch and the app window' : ''}. Open it with: claude-nonstop ui`);
  say('To go back: node scripts/try-local.js off');
}

function off() {
  if (!fs.existsSync(BEFORE)) fail('the installed version is in use already');
  stop();
  inApp("await at('native').remove()");
  fs.rmSync(APP, { recursive: true, force: true });
  rename(BEFORE, APP);
  if (fs.existsSync(CONFIG_BEFORE)) rename(CONFIG_BEFORE, CONFIG);
  start();
  say(`Back on the installed version ${versionOf(APP)}.`);
}

const [what, ...args] = process.argv.slice(2);
if (what === 'on') on(args);
else if (what === 'off') off();
else if (what === 'status') say(fs.existsSync(BEFORE) ? `This folder's version is in use. The installed one (${versionOf(BEFORE)}) is kept.` : `The installed version (${versionOf(APP) || 'none'}) is in use.`);
else {
  say('usage: node scripts/try-local.js on [--native <folder>] | off | status');
  process.exitCode = 2;
}
