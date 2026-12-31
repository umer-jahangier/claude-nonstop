'use strict';

// The native programs: the notch with the taskbar widget, and the app window. They're optional.
// Without them everything else works the same, and the page opens in the browser.
//
// A release carries them ready-made, one archive for each kind of computer, signed with the same
// key as claude-nonstop itself (src/update.js). They lie in one folder beside the app, and always
// under the same name, so the Start menu, a pin on the taskbar and the notch's own "Open app" go
// on working after an update. Windows doesn't let a running program's file be overwritten, but it
// does let it be renamed: the old one steps aside, and is deleted once it has ended.

const fs = require('fs');
const os = require('os');
const path = require('path');
const { spawn, spawnSync } = require('child_process');
const paths = require('./paths');
const config = require('./config');
const { log, ensureHome, writeJson } = require('./files');
const pkg = require('../package.json');

const ROOT = path.join(paths.HOME, 'native');
const WIN = process.platform === 'win32';
const NAMES = {
  notch: WIN ? 'claude-nonstop-notch.exe' : 'claude-nonstop-notch',
  app: WIN ? 'claude-nonstop-app.exe' : process.platform === 'darwin' ? 'claude-nonstop.app' : 'claude-nonstop-app',
};
// What a release carries. macOS gets one program for both kinds of Mac.
const TARGETS = ['win32-x64', 'win32-arm64', 'darwin-universal', 'linux-x64', 'linux-arm64'];
const VERSION = path.join(ROOT, 'version');

const target = (platform = process.platform, arch = process.arch) => {
  const t = platform === 'darwin' ? 'darwin-universal' : `${platform}-${arch}`;
  return TARGETS.includes(t) ? t : null;
};
const archiveName = (version, t) => `claude-nonstop-native-${version}-${t}.tar.gz`;
// What the signature covers. The other archive's text starts differently, so neither signature
// can ever stand for the other, nor one computer's programs for another's.
const signedText = (version, t, sha256) => `claude-nonstop-native ${version} ${t}\nsha256 ${sha256}\n`;
const addressOf = (version, name) => `${process.env.CLAUDE_NONSTOP_NATIVE_URL || `https://github.com/umer-jahangier/claude-nonstop/releases/download/v${version}`}/${name}`;

// A build of your own can be tried with CLAUDE_NONSTOP_NATIVE=<folder>. Nothing is downloaded then.
const own = () => process.env.CLAUDE_NONSTOP_NATIVE || null;
const folder = () => own() || ROOT;
// In a checkout the programs come from `cargo build`, not from a release.
const checkout = () => fs.existsSync(path.join(__dirname, '..', '.git'));

const executable = (name, file) => (name === 'app' && file.endsWith('.app') ? path.join(file, 'Contents', 'MacOS', 'claude-nonstop-app') : file);

// Whether there's anything to download for this copy on this computer.
const NOT_HERE = 'The notch and the app window come with a release. This copy runs from its source folder.';
const available = () => Boolean(target()) && process.env.CLAUDE_NONSTOP_NO_NATIVE !== '1' && (!checkout() || Boolean(process.env.CLAUDE_NONSTOP_NATIVE_URL));

// The full path of one of them, or null when it isn't there.
function program(name) {
  const file = executable(name, path.join(folder(), NAMES[name]));
  return fs.existsSync(file) ? file : null;
}

function installedVersion() {
  try {
    return fs.readFileSync(VERSION, 'utf8').trim();
  } catch {
    return null;
  }
}

// Where the Linux desktop is. A gateway that systemd started before it doesn't know, but systemd
// is told once the desktop is there. Null when there's none.
function desktopEnv() {
  const has = (env) => env.DISPLAY || env.WAYLAND_DISPLAY;
  if (has(process.env)) return process.env;
  const r = spawnSync('systemctl', ['--user', 'show-environment'], { encoding: 'utf8', timeout: 5000 });
  const env = { ...process.env };
  for (const line of String(r.stdout || '').split('\n')) {
    const [, name, value] = /^(DISPLAY|WAYLAND_DISPLAY|XAUTHORITY|XDG_CURRENT_DESKTOP|XDG_SESSION_TYPE|DBUS_SESSION_BUS_ADDRESS)=(.*)$/.exec(line) || [];
    if (name) env[name] = value;
  }
  return has(env) ? env : null;
}

// Starts one of them, on its own feet: it goes on when this process ends. A second start of the
// app brings the first one forward, and a second notch ends by itself.
function open(name, args = []) {
  const file = program(name);
  if (!file) return false;
  const env = process.platform === 'linux' ? desktopEnv() : process.env;
  if (!env) return false;
  // As a systemd service, everything this gateway starts would end with it.
  const apart = process.platform === 'linux' && process.env.CLAUDE_NONSTOP_SUPERVISED === '1';
  const [cmd, all] = apart ? ['systemd-run', ['--user', '--scope', '--quiet', '--collect', file, ...args]] : [file, args];
  try {
    const child = spawn(cmd, all, { detached: true, stdio: 'ignore', cwd: path.dirname(file), env });
    child.on('error', (err) => log(`native: ${name} didn't start: ${err.message}`));
    child.unref();
    return true;
  } catch (err) {
    log(`native: ${name} didn't start: ${err.message}`);
    return false;
  }
}

// The notch and the widget are one program. It ends by itself when both are switched off.
const wanted = (cfg) => Boolean(cfg.notch.on || cfg.widget.on);
let wasWanted = null;
function follow(cfg) {
  const now = wanted(cfg);
  if (now && !wasWanted) open('notch');
  wasWanted = now;
}

// ---------------------------------------------------------------- holding the addresses

// With door.json there, the notch program holds the gateway's addresses while the gateway sleeps
// (rest.js). It says which ones, and what to start. Nothing in it is secret.
const DOOR = path.join(paths.HOME, 'door.json');
const writeDoor = (addresses) => writeJson(DOOR, { addresses, run: [process.execPath, paths.APP_SCRIPT, 'serve', '--behind'] });
const forgetDoor = () => fs.rmSync(DOOR, { force: true });
const hasDoor = () => fs.existsSync(DOOR);

// At login, and for every command that needs the gateway: the notch program answers for it.
// False when it doesn't, and then the gateway has to run by itself.
async function startDoor(cfg) {
  if (!cfg.sleeps || !program('notch')) return false;
  const { addresses, answeredByAnother } = require('./server');
  writeDoor(addresses(cfg, Boolean(require('./tls').serverOptions())));
  if (open('notch') && (await answeredByAnother(cfg.port))) return true;
  log("rest: the notch program doesn't answer, so the gateway runs without it");
  forgetDoor();
  spawnSync(program('notch'), ['--quit'], { windowsHide: true, timeout: 10000 });
  return false;
}

// Ends the notch program and with it the addresses it holds.
function closeDoor() {
  if (!hasDoor()) return;
  forgetDoor();
  if (program('notch')) spawnSync(program('notch'), ['--quit'], { windowsHide: true, timeout: 10000 });
}

let later = false;
const replaceLater = (yes) => (later = yes);

// ---------------------------------------------------------------- putting them in place

// Whether it starts at all on this computer: a system library may be missing, or it may be built
// for a newer system. Asked before the old one is touched.
function works(name, file) {
  return new Promise((resolve) => {
    let out = '';
    let child;
    try {
      child = spawn(executable(name, file), ['--version'], { stdio: ['ignore', 'pipe', 'ignore'], windowsHide: true, timeout: 20000 });
    } catch {
      return resolve(false);
    }
    child.stdout.on('data', (d) => (out += d));
    child.on('error', () => resolve(false));
    child.on('close', (code) => resolve(code === 0 && /^claude-nonstop-(notch|app) \d/.test(out)));
  });
}

const nap = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function rename(from, to) {
  for (let attempt = 0; ; attempt++) {
    try {
      return fs.renameSync(from, to);
    } catch (err) {
      // Windows can briefly refuse while antivirus looks at a new file.
      if (attempt >= 30 || !['EPERM', 'EACCES', 'EBUSY'].includes(err.code)) throw err;
      await nap(100);
    }
  }
}

// What an earlier update left behind, because it was still running then.
function sweep() {
  let left = [];
  try {
    left = fs.readdirSync(ROOT).filter((n) => /^\.(old|new)-/.test(n));
  } catch {}
  for (const name of left) {
    try {
      fs.rmSync(path.join(ROOT, name), { recursive: true, force: true });
    } catch {}
  }
}

// Swaps in the programs from `from`. If any of it goes wrong, the earlier ones are put back.
async function putInPlace(from, version) {
  const steps = [];
  const mark = `${process.pid}-${Date.now()}`;
  const problems = [];
  try {
    for (const file of Object.values(NAMES)) if (!fs.existsSync(path.join(from, file))) throw new Error(`the download is missing ${file}`);
    for (const [name, file] of Object.entries(NAMES)) if (!(await works(name, path.join(from, file)))) problems.push(name);
    if (problems.length === Object.keys(NAMES).length) throw new Error("the programs don't start on this computer");
    // The programs, and what lies beside them: licences, and an icon on Linux.
    for (const file of fs.readdirSync(from)) {
      if (problems.some((name) => NAMES[name] === file)) continue;
      const next = path.join(from, file);
      const place = path.join(ROOT, file);
      const aside = path.join(ROOT, `.old-${mark}-${file}`);
      if (fs.existsSync(place)) {
        await rename(place, aside);
        steps.push(() => rename(aside, place));
      }
      await rename(next, place);
      steps.push(() => rename(place, next));
    }
  } catch (err) {
    for (const undo of steps.reverse()) await undo().catch(() => {});
    throw err;
  }
  fs.writeFileSync(VERSION, `${version}\n`, { mode: 0o600 });
  return problems;
}

async function install(version) {
  const update = require('./update');
  const { downloadFile } = require('./http');
  const t = target();
  ensureHome();
  fs.mkdirSync(ROOT, { recursive: true, mode: 0o700 });
  sweep();
  const work = fs.mkdtempSync(path.join(ROOT, '.new-'));
  try {
    const archive = path.join(work, 'native.tar.gz');
    const signature = path.join(work, 'native.tar.gz.sig');
    await downloadFile(addressOf(version, archiveName(version, t)), archive);
    await downloadFile(addressOf(version, `${archiveName(version, t)}.sig`), signature);
    // Checked before anything in it is unpacked, let alone run.
    if (!update.signedByUs(signedText(version, t, update.sha256File(archive)), fs.readFileSync(signature, 'utf8'))) {
      throw new Error("the download isn't signed by the claude-nonstop release key; not installed");
    }
    const out = path.join(work, 'out');
    fs.mkdirSync(out);
    // A relative name keeps Windows drive letters away from tar's "host:path" parsing.
    const r = spawnSync('tar', ['-xzf', '../native.tar.gz'], { cwd: out, windowsHide: true, encoding: 'utf8' });
    if (r.error || r.status !== 0) throw new Error(`couldn't unpack it: ${(r.stderr || (r.error && r.error.message) || '').trim()}`);
    const problems = await putInPlace(out, version);
    for (const name of problems) log(`native: ${name} ${version} doesn't start on this computer; left out`);
    menuEntry(true);
    log(`native: ${version} installed`);
    return problems;
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
    sweep();
  }
}

// Makes sure the programs belong to this version of claude-nonstop, and that the notch runs if
// it's on. Never throws: { ok, changed, why }, with `why` in plain words.
let busy = null;
let last = null;
function ensure() {
  if (!busy) {
    busy = sure()
      .then((r) => (last = r))
      .finally(() => (busy = null));
  }
  return busy;
}

async function sure() {
  if (own()) return { ok: true, changed: false };
  if (!target()) return { ok: false, changed: false, why: "There's no notch or app window for this kind of computer yet. The page opens in your browser." };
  if (!available()) return { ok: false, changed: false, why: NOT_HERE };
  if (installedVersion() === pkg.version && (program('notch') || program('app'))) return { ok: true, changed: false };
  try {
    const left = await install(pkg.version);
    if (!later && wanted(config.load())) open('notch', ['--replace']);
    return { ok: true, changed: true, left };
  } catch (err) {
    log(`native: ${pkg.version} wasn't installed: ${err.message}`);
    const missing = /HTTP 404/.test(err.message);
    const net = /HTTP|timed out|ENOTFOUND|ECONN|EAI_AGAIN|ETIMEDOUT|ENETUNREACH/.test(`${err.message} ${err.code || ''}`);
    const kept = program('notch') || program('app') ? ' The version you had keeps working.' : ' The page opens in your browser instead.';
    const why = missing
      ? `Version ${pkg.version} has no notch and app window for this computer.${kept}`
      : net
        ? `Couldn't download the notch and app window.${kept} claude-nonstop tries again by itself.`
        : `The notch and app window weren't installed: ${/signed/.test(err.message) ? "the download didn't pass its safety check" : /don't start/.test(err.message) ? "they don't start on this computer" : 'something went wrong while putting them in place'}.${kept} claude-nonstop.log says more.`;
    return { ok: false, changed: false, why };
  }
}

// For the page and `claude-nonstop status`.
const status = () => ({ notch: Boolean(program('notch')), app: Boolean(program('app')), available: Boolean(own()) || available(), installing: Boolean(busy), why: last && !last.ok ? last.why : null });

// ---------------------------------------------------------------- where programs are listed

const linuxEntry = () => path.join(process.env.XDG_DATA_HOME || path.join(os.homedir(), '.local', 'share'), 'applications', 'claude-nonstop.desktop');
// Starts the notch with the desktop. The gateway may have been there long before it.
const linuxStart = () => path.join(process.env.XDG_CONFIG_HOME || path.join(os.homedir(), '.config'), 'autostart', 'claude-nonstop-notch.desktop');
const macEntry = () => path.join(os.homedir(), 'Applications', 'claude-nonstop.app');

// The Start menu on Windows, the applications of a Linux desktop, and Applications on a Mac.
function menuEntry(on) {
  const app = program('app');
  try {
    if (WIN) {
      if (app) spawnSync(app, ['--start-menu', on ? 'on' : 'off'], { windowsHide: true, timeout: 20000 });
    } else if (process.platform === 'darwin') {
      const entry = macEntry();
      if (fs.lstatSync(entry, { throwIfNoEntry: false })?.isSymbolicLink()) fs.unlinkSync(entry);
      if (on && app) {
        fs.mkdirSync(path.dirname(entry), { recursive: true });
        fs.symlinkSync(path.join(folder(), NAMES.app), entry);
      }
    } else {
      const entry = linuxEntry();
      const notch = program('notch');
      for (const [file, there] of [[entry, app], [linuxStart(), notch]]) if (!on || !there) fs.rmSync(file, { force: true });
      if (!on) return;
      const quote = (s) => `"${s.replace(/(["\\`$])/g, '\\$1').replace(/%/g, '%%')}"`;
      const icon = path.join(folder(), 'claude-nonstop.png');
      if (notch) {
        fs.mkdirSync(path.dirname(linuxStart()), { recursive: true });
        fs.writeFileSync(linuxStart(), `[Desktop Entry]\nType=Application\nName=claude-nonstop notch\nComment=Ends by itself when the notch and the tray icon are off\nExec=${quote(notch)}\nTerminal=false\nNoDisplay=true\n`);
      }
      if (!app) return;
      fs.mkdirSync(path.dirname(entry), { recursive: true });
      fs.writeFileSync(entry, `[Desktop Entry]\nType=Application\nName=claude-nonstop\nComment=Accounts, keys and limits\nExec=${quote(app)}\n${fs.existsSync(icon) ? `Icon=${icon}\n` : ''}Terminal=false\nCategories=Development;Utility;\n`);
    }
  } catch (err) {
    log(`native: the menu entry: ${err.message}`);
  }
}

// ---------------------------------------------------------------- removing

const running = (name) => {
  const file = program(name);
  if (file) spawnSync(file, ['--quit'], { windowsHide: true, timeout: 10000 });
};

// Ends both programs and deletes them with everything they wrote.
async function remove() {
  const had = Boolean(program('notch') || program('app'));
  if (!own()) menuEntry(false);
  running('app');
  running('notch');
  // They need a moment to end before Windows lets go of their files.
  for (let i = 0; i < 50 && fs.existsSync(ROOT); i++) {
    try {
      fs.rmSync(ROOT, { recursive: true, force: true });
    } catch {
      await nap(100);
    }
  }
  const files = ['door.json', 'wake.json', 'memory.json', 'notch.json', 'notch.log', 'app.log', 'app-window.json', 'app-data', 'cache'].map((n) => path.join(paths.HOME, n));
  for (let i = 0; i < 50 && files.some((f) => fs.existsSync(f)); i++) {
    for (const f of files) {
      try {
        fs.rmSync(f, { recursive: true, force: true });
      } catch {}
    }
    if (files.some((f) => fs.existsSync(f))) await nap(100);
  }
  if (fs.existsSync(ROOT)) log('native: some files are still in use and stay until they are deleted by hand');
  return had;
}

module.exports = { ROOT, NAMES, TARGETS, target, archiveName, signedText, folder, program, installedVersion, open, follow, writeDoor, forgetDoor, startDoor, closeDoor, replaceLater, ensure, install, status, menuEntry, remove };
