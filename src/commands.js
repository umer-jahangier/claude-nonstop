'use strict';

// The management commands: everything except launching Claude Code.

const fs = require('fs');
const os = require('os');
const path = require('path');
const { spawn } = require('child_process');
const paths = require('./paths');
const config = require('./config');
const vault = require('./vault');
const keys = require('./keys');
const relay = require('./relay');
const accounts = require('./accounts');
const state = require('./state');
const causes = require('./causes');
const claude = require('./claude');
const keystore = require('./keystore');
const desktop = require('./desktop');
const marketplace = require('./marketplace');
const hostsfile = require('./hostsfile');
const system = require('./system');
const tls = require('./tls');
const service = require('./service');
const shell = require('./shell');
const clients = require('./clients');
const codex = require('./codex');
const prompt = require('./prompt');
const openaiAuth = require('./openai-auth');
const providers = require('./providers');
const { gatewayRunning, gatewayUrl } = require('./launch');
const { FRIENDLY_HOST } = require('./hosts');
const { ensureHome, readJson, log } = require('./files');
const pkg = require('../package.json');

const out = (line = '') => process.stdout.write(`${line}\n`);
const say = (message) => process.stderr.write(`claude-nonstop: ${message}\n`);
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function ago(at) {
  const m = Math.max(0, Math.round((Date.now() - at) / 60000));
  if (m === 0) return 'just now';
  if (m < 60) return `${m} min ago`;
  return `${Math.round(m / 60)} h ago`;
}

function describeKeyCheck(c, entry) {
  if (!c) return 'not checked yet';
  return c.verdict === 'ok' ? 'works' : causes.aboutCheck('key', entry, c);
}

function describeAccountCheck(c, u, account) {
  const used = u && u.session ? `; ${require('./usage').describe(u)}` : '';
  if (!c) return `not checked yet${used}`;
  const problem = causes.problem('account', account, c);
  return `${problem ? problem.text.replace(/\.$/, '') : c.ok ? 'had usage left' : 'not checked since something went wrong'} (${ago(c.at)})${used}`;
}

function requireClaude() {
  const bin = claude.findClaude();
  if (!bin) throw new Error("can't find Claude Code (the `claude` command). Install it from https://code.claude.com/docs/en/setup");
  return bin;
}

// Finds an item by its number in the list (1-based) or by its label.
function pickItem(list, ref, noun) {
  const n = Number(ref);
  const item = Number.isInteger(n) && n >= 1 ? list[n - 1] : list.find((x) => x.label.toLowerCase() === String(ref || '').toLowerCase());
  if (!item) throw new Error(`no ${noun} "${ref || ''}". See the numbers with \`claude-nonstop status\`.`);
  return item;
}

function openBrowser(url) {
  const opts = { detached: true, stdio: 'ignore', windowsHide: true };
  if (process.platform === 'linux' && !process.env.DISPLAY && !process.env.WAYLAND_DISPLAY) return false;
  try {
    const cmd =
      process.platform === 'darwin'
        ? ['open', [url]]
        : process.platform === 'win32'
          ? ['rundll32', ['url.dll,FileProtocolHandler', url]]
          : ['xdg-open', [url]];
    const child = spawn(cmd[0], cmd[1], opts);
    child.on('error', () => {});
    child.unref();
    return true;
  } catch {
    return false;
  }
}

async function ensureServer(cfg) {
  if (await gatewayRunning(cfg)) return true;
  service.startDetached();
  for (let i = 0; i < 60; i++) {
    await sleep(100);
    if (await gatewayRunning(cfg)) return true;
  }
  return false;
}

// ---------------------------------------------------------------- serve / ui / status

async function serve(args) {
  const cfg = config.load();
  if (await gatewayRunning(cfg)) {
    if (!args.includes('--background')) say(`already running on ${gatewayUrl(cfg)}`);
    return 0;
  }
  if (args.includes('--background')) {
    service.startDetached();
    return 0;
  }
  try {
    marketplace.ensure();
  } catch {}
  // With the gateway asleep most of the time, the notch program answers in its place.
  if (await require('./native').startDoor(cfg)) return 0;
  try {
    await require('./server').serve();
  } catch (err) {
    if (err.code === 'EADDRINUSE') {
      say(`port ${cfg.port} is used by another program. Set a different "port" in ${paths.CONFIG}.`);
      return 1;
    }
    throw err;
  }
  say(`gateway and web UI running on ${gatewayUrl(cfg)} (Ctrl-C stops them)`);
  return new Promise(() => {});
}

async function ui(args = []) {
  ensureHome();
  const cfg = config.load();
  const v = vault.loadWithTokens();
  if (!(await ensureServer(cfg))) {
    say(`couldn't start the local server; details are in ${paths.GATEWAY_LOG}`);
    return 1;
  }
  // The app's own window, when it's installed. It asks the gateway for a link of its own, so
  // nothing secret is on its command line. The browser is there for everybody else.
  if (!args.includes('--no-open') && !args.includes('--browser') && require('./native').open('app')) {
    out('Opened the claude-nonstop app. To use your browser instead: claude-nonstop ui --browser');
    return 0;
  }
  const url = `${uiUrl(cfg)}/auth?t=${encodeURIComponent(v.uiToken)}`;
  // What the browser is started with can be seen by other programs, so it gets a link that works
  // once. The lasting one is only printed.
  if (!args.includes('--no-open') && openBrowser((await linkOnce(cfg, v)) || url)) out(`Opened the claude-nonstop web UI. If no browser window appeared, open:\n  ${url}`);
  else out(`Open the claude-nonstop web UI at:\n  ${url}`);
  return 0;
}

// A link to the page that works once, for 30 seconds.
async function linkOnce(cfg, v) {
  const r = await require('./http').request(`${gatewayUrl(cfg)}/api/app-link`, { method: 'POST', body: '{}', headers: { authorization: `Bearer ${v.notchToken}`, 'content-type': 'application/json' }, timeoutMs: 5000 });
  try {
    const { pathname, search } = new URL(JSON.parse(r.body).url);
    return r.status === 200 ? `${uiUrl(cfg)}${pathname}${search}` : null;
  } catch {
    return null;
  }
}

// The web UI's address, as the running server reported it: http://claude-nonstop.localhost
// when it could take port 80, otherwise the same name with the gateway's port.
function uiUrl(cfg) {
  const info = readJson(paths.SERVER, null);
  return (info && info.uiUrl) || `http://${FRIENDLY_HOST}:${cfg.port}`;
}

async function status() {
  ensureHome();
  const cfg = config.load();
  const v = vault.loadWithTokens();
  const s = state.load();
  const running = await gatewayRunning(cfg);
  out(`claude-nonstop ${pkg.version}`);
  const bin = claude.findClaude();
  const cv = bin ? await claude.version(bin) : null;
  const note = cv && !claude.atLeast(cv) ? ', update it with `claude update` so sessions continue by themselves after limits' : '';
  out(`  Claude Code        ${bin ? `${bin}${cv ? ` (${cv.join('.')}${note})` : ''}` : 'not found'}`);
  out(`  Secrets            encrypted, key in ${keystore.describe()}`);
  out(`  Gateway            ${running ? `running on ${gatewayUrl(cfg)}` : 'not running'}${service.status().installed ? ', starts at login' : ''}`);
  if (running) out(`  Web UI             ${uiUrl(cfg)}  (open it with \`claude-nonstop ui\`)`);
  out(`  Updates            ${cfg.autoUpdate === false ? 'off' : 'install themselves'}`);
  out(`  claude shortcut    ${shell.status().installed ? 'on' : 'off'}`);
  const d = desktop.status(desktop.settings(cfg, v));
  const noNotch = cfg.notch.on || cfg.widget.on ? require('./supervise').liveHooksOff(cfg) : null;
  if (noNotch) out(`  Notch              shows less about terminal sessions: ${noNotch}`);
  out(`  Desktop app        ${!d.installed ? 'not installed' : d.automatic ? 'set up to use the gateway' : 'not set up yet (run `claude-nonstop desktop`)'}`);
  out(`  Codex              ${!codex.installed() ? 'not installed' : codex.status(cfg).wired ? 'set up to use the gateway (no OpenAI sign-in needed)' : 'not set up yet (run `claude-nonstop connect codex`)'}`);
  // Where a new terminal session starts: the cable's line, else the first line in your order
  // with usage left. The gateway serves the desktop app from the API keys in that order.
  const usable = (l) => (l.type === 'account' ? !(s.accounts[l.item.id] && !s.accounts[l.item.id].ok) : !state.isCoolingDown(l.item.id, cfg.cooldownMinutes));
  const next = relay.active(cfg, v.keys).find(usable);
  out(`  Sessions start on  ${next ? `${next.item.label}${next.type === 'key' ? ' (API key)' : ''}${cfg.pinned ? ' (the cable)' : ''}` : 'nothing with usage left'}`);
  out(`  Last session       ${s.current ? `${s.current} (${ago(s.currentAt)})` : 'none yet'}`);
  out('');
  out('Your accounts and API keys, tried in this order:');
  relay.lines(cfg, v.keys).forEach((l, i) => out(`  ${describeLine(cfg, s, l, i)}`));
  if (!v.keys.length) out('  (no API keys yet. Add some with `claude-nonstop ui` or `claude-nonstop keys add`.)');
  out('');
  out('Change the order with `claude-nonstop move <n> up|down`, or drag lines in `claude-nonstop ui`.');
  return 0;
}

function describeLine(cfg, s, l, i) {
  const paused = relay.isPaused(cfg, l.type, l.item) ? ' (paused)' : '';
  const p = providers.of(l.item);
  const what = l.type === 'account'
    ? `${l.item.label} (${accounts.serviceName(l.item)} account)${paused}: ${describeAccountCheck(s.accounts[l.item.id], s.usage[l.item.id], l.item)}`
    : `${l.item.label} (${p.name} API key ${keys.mask(l.item.key)})${paused}: ${describeKeyCheck(s.keys[l.item.id], l.item)}`;
  return `${i + 1}. ${what}`;
}

// ---------------------------------------------------------------- the relay order

// `move <n> up|down`, `pause <n>`, `resume <n>`: n is a line's number in `status` or its name.
function pickLine(ref) {
  const all = relay.lines(config.load(), vault.loadWithTokens().keys);
  const n = Number(ref);
  const line = Number.isInteger(n) && n >= 1 ? all[n - 1] : all.find((l) => l.item.label.toLowerCase() === String(ref || '').toLowerCase());
  if (!line) throw new Error(`no account or key "${ref || ''}". See the numbers with \`claude-nonstop status\`.`);
  return line;
}

function moveCommand([ref, direction] = []) {
  if (direction !== 'up' && direction !== 'down') {
    say('usage: claude-nonstop move <n> up|down');
    return 1;
  }
  const line = pickLine(ref);
  const all = vault.load().keys;
  config.update((c) => (c.order = relay.moved(c, all, line.type, line.item.id, direction)));
  const v = vault.loadWithTokens();
  const cfg = config.load();
  const s = state.load();
  out('Your accounts and API keys, tried in this order:');
  relay.lines(cfg, v.keys).forEach((l, i) => out(`  ${describeLine(cfg, s, l, i)}`));
  return 0;
}

function pauseCommand(paused, [ref] = []) {
  const line = pickLine(ref);
  config.update((c) => {
    if (line.type === 'account') c.accounts.find((a) => a.id === line.item.id).enabled = !paused;
    else c.pausedKeys = [...(c.pausedKeys || []).filter((k) => k !== line.item.id), ...(paused ? [line.item.id] : [])];
  });
  out(paused ? `${line.item.label} is paused. It stays saved but isn't used until you resume it.` : `${line.item.label} is back in use.`);
  return 0;
}

// ---------------------------------------------------------------- keys

async function checkAllKeys() {
  const v = vault.loadWithTokens();
  const cfg = config.load();
  if (!v.keys.length) {
    out('No API keys yet. Add one with `claude-nonstop keys add` or `claude-nonstop ui`.');
    return 0;
  }
  out('API keys, tried top to bottom:');
  for (const [i, entry] of v.keys.entries()) {
    const check = await keys.check(entry, cfg);
    out(`  ${i + 1}. ${entry.label.padEnd(16)} ${keys.mask(entry.key).padEnd(20)} ${describeKeyCheck(check, entry)}`);
  }
  return 0;
}

async function addKey(label) {
  const key = await prompt.secret('Paste your Claude or OpenAI API key (it stays hidden): ');
  const problem = keys.problemWith(key);
  if (problem) {
    say(`can't save it: ${problem}`);
    return 1;
  }
  let entry;
  try {
    entry = vault.update((v) => {
      if (v.keys.some((k) => k.id === keys.fingerprint(key))) throw new Error('that key is already saved');
      const created = keys.newEntry(key, label.trim().slice(0, 60), v.keys.length + 1);
      v.keys.push(created);
      return created;
    });
  } catch (err) {
    say(err.message);
    return 1;
  }
  log(`added API key "${entry.label}"`);
  const check = await keys.check(entry, config.load());
  out(`Saved "${entry.label}" (${keys.mask(key)}): ${describeKeyCheck(check, entry)}`);
  return 0;
}

function removeKey(ref) {
  const entry = pickItem(vault.load().keys, ref, 'key');
  vault.update((v) => {
    v.keys = v.keys.filter((k) => k.id !== entry.id);
  });
  state.forgetKey(entry.id);
  out(`Removed "${entry.label}".`);
  return 0;
}

function keysCommand([sub, ...rest] = []) {
  if (!sub || sub === 'list' || sub === 'check') return checkAllKeys();
  if (sub === 'add') return addKey(rest.join(' '));
  if (sub === 'remove' || sub === 'rm') return removeKey(rest[0]);
  say(`unknown command: keys ${sub}`);
  return 1;
}

// ---------------------------------------------------------------- accounts

async function listAccounts() {
  const cfg = config.load();
  const bin = claude.findClaude();
  const s = state.load();
  out('Subscription accounts, tried in this order:');
  for (const [i, a] of cfg.accounts.entries()) {
    const login = bin || accounts.notClaude(a) ? await accounts.status(a, bin) : { loggedIn: null, error: 'Claude Code was not found' };
    const who = login.loggedIn ? `signed in${login.email ? ` as ${login.email}` : ''}${login.plan ? ` (${login.plan})` : ''}` : login.loggedIn === false ? 'not signed in' : `sign-in not checked (${login.error})`;
    out(`  ${i + 1}. ${a.label} (${accounts.serviceName(a)})${a.enabled === false ? ' (off)' : ''}: ${who}; ${describeAccountCheck(s.accounts[a.id], s.usage[a.id], a)}`);
  }
  out('');
  out('Add one with `claude-nonstop accounts add "Work"` (a Claude account), `claude-nonstop accounts add "Work" --chatgpt` or `--gemini`, or in `claude-nonstop ui`.');
  return 0;
}

// Signs in to a ChatGPT account: OpenAI's own page in the browser, caught by openai-auth.js.
async function signInChatgpt(account) {
  const login = await openaiAuth.startLogin(account.id);
  out(`Sign in to "${account.label}" in the browser window that opens (OpenAI's own sign-in page).`);
  if (!openBrowser(login.url)) out(`Open this address in a browser:\n  ${login.url}`);
  else out(`No window? Open this address:\n  ${login.url}`);
  let creds;
  try {
    creds = await login.done;
  } catch (err) {
    say(`sign-in didn't finish: ${causes.plain(err, 'The sign-in page').replace(/\.$/, '')}. Try again with \`claude-nonstop accounts login ${account.label}\`.`);
    return 1;
  }
  state.forgetAccount(account.id);
  const check = await accounts.probeChatgpt(account);
  out(`Signed in to "${account.label}"${creds.email ? ` as ${creds.email}` : ''}${creds.plan ? ` (${creds.plan})` : ''}: ${check.ok ? 'it has usage left' : causes.aboutCheck('account', account, check)}`);
  return 0;
}

// Signs in to a Google account for Gemini: Google's own page, caught by google-auth.js.
async function signInGemini(account) {
  const login = await require('./google-auth').startLogin(account.id);
  out(`Sign in to "${account.label}" with Google in the browser window that opens.`);
  if (!openBrowser(login.url)) out(`Open this address in a browser:\n  ${login.url}`);
  else out(`No window? Open this address:\n  ${login.url}`);
  let creds;
  try {
    creds = await login.done;
  } catch (err) {
    say(`sign-in didn't finish: ${causes.plain(err, 'The sign-in page').replace(/\.$/, '')}. Try again with \`claude-nonstop accounts login ${account.label}\`.`);
    return 1;
  }
  state.forgetAccount(account.id);
  const check = await accounts.probeGemini(account);
  out(`Signed in to "${account.label}"${creds.email ? ` as ${creds.email}` : ''}${creds.tier ? ` (${creds.tier})` : ''}: ${check.ok ? 'it has usage left' : causes.aboutCheck('account', account, check)}`);
  return 0;
}

async function signIn(account, bin) {
  if (accounts.isChatgpt(account)) return signInChatgpt(account);
  if (accounts.isGemini(account)) return signInGemini(account);
  out(`Sign in to "${account.label}" in the browser window that opens (Anthropic's own sign-in page).`);
  const code = await claude.runInteractive(bin, accounts.LOGIN_ARGS, accounts.env(account));
  state.forgetAccount(account.id);
  if (code !== 0) {
    say(`sign-in didn't finish. Try again with \`claude-nonstop accounts login ${account.label}\`.`);
    return code;
  }
  const check = await accounts.probe(account, bin);
  out(`Signed in to "${account.label}": ${check.ok ? 'it has usage left' : causes.aboutCheck('account', account, check)}`);
  if (process.stdin.isTTY && (await prompt.confirm(`Bring "${account.label}"'s cloud sessions to this computer, so you can resume them here?`, true))) {
    await sessionsCommand(['import', account.label]);
  }
  return 0;
}

async function accountsCommand([sub, ...rest] = []) {
  if (!sub || sub === 'list') return listAccounts();
  const cfg = config.load();
  if (sub === 'add') {
    const flags = new Set(rest.filter((a) => a.startsWith('--')));
    const label = rest.filter((a) => !a.startsWith('--')).join(' ').trim().slice(0, 60) || `Account ${cfg.accounts.length + 1}`;
    // --import-gemini is kept as another name: Gemini CLI's sign-in can't be taken over now
    // (Google no longer serves its client), so it signs in too.
    if (flags.has('--gemini') || flags.has('--google') || flags.has('--import-gemini')) {
      const account = accounts.createGemini(label);
      config.update((c) => c.accounts.push(account));
      log(`added Gemini account "${account.label}"`);
      return signInGemini(account);
    }
    if (flags.has('--chatgpt') || flags.has('--openai') || flags.has('--codex') || flags.has('--import-codex')) {
      const account = accounts.createChatgpt(label);
      config.update((c) => c.accounts.push(account));
      log(`added ChatGPT account "${account.label}"`);
      if (flags.has('--import-codex')) {
        try {
          const creds = openaiAuth.importCodexAuth(account.id);
          const check = await accounts.probeChatgpt(account);
          out(`Added "${account.label}" with Codex's sign-in${creds.email ? ` (${creds.email})` : ''}: ${check.ok ? 'it has usage left' : causes.aboutCheck('account', account, check)}`);
          return 0;
        } catch (err) {
          config.update((c) => (c.accounts = c.accounts.filter((a) => a.id !== account.id)));
          say(err.message);
          return 1;
        }
      }
      return signInChatgpt(account);
    }
    const bin = requireClaude();
    const account = accounts.createProfile(label);
    config.update((c) => c.accounts.push(account));
    log(`added account "${account.label}"`);
    return signIn(account, bin);
  }
  if (sub === 'login') {
    const account = pickItem(cfg.accounts, rest[0] || '1', 'account');
    return signIn(account, accounts.notClaude(account) ? null : requireClaude());
  }
  if (sub === 'check') {
    const bin = cfg.accounts.some((a) => a.enabled !== false && !accounts.notClaude(a)) ? requireClaude() : claude.findClaude();
    for (const a of cfg.accounts.filter((x) => x.enabled !== false)) {
      const r = await accounts.probe(a, bin);
      out(`  ${a.label}: ${r.ok ? 'has usage left' : causes.aboutCheck('account', a, r)}`);
    }
    return 0;
  }
  if (sub === 'on' || sub === 'off') {
    const account = pickItem(cfg.accounts, rest[0], 'account');
    config.update((c) => {
      c.accounts.find((a) => a.id === account.id).enabled = sub === 'on';
    });
    out(`${account.label} is ${sub}.`);
    return 0;
  }
  if (sub === 'remove' || sub === 'rm') {
    const account = pickItem(cfg.accounts, rest[0], 'account');
    if (account.kind !== 'profile' && !accounts.notClaude(account)) {
      say('the main account is your normal Claude Code login. Turn it off with `claude-nonstop accounts off 1` instead.');
      return 1;
    }
    if (!(await prompt.confirm(`Sign out of "${account.label}" and remove it?`, false))) return 0;
    await accounts.remove(account, claude.findClaude());
    config.update((c) => {
      c.accounts = c.accounts.filter((a) => a.id !== account.id);
    });
    out(`Removed "${account.label}".`);
    return 0;
  }
  say(`unknown command: accounts ${sub}`);
  return 1;
}

// ---------------------------------------------------------------- other tools

// How to point other tools at the gateway: Codex (the Responses API), Cursor and anything
// else that takes an OpenAI-compatible base address, and Claude Code itself.
function connectCommand(args = []) {
  ensureHome();
  const cfg = config.load();
  const v = vault.loadWithTokens();
  const url = gatewayUrl(cfg);
  const show = (name) => !args.length || args.includes(name);
  out(`Gateway address   ${url}`);
  out(`Gateway token     ${v.gatewayToken}`);
  out('Any account or API key in your order can answer any of these tools; a request for a model');
  out(`from the other service goes to that line's default (${cfg.models.anthropic} / ${cfg.models.openai}).`);
  if (show('codex')) {
    out('');
    if (codex.installed() && !args.includes('--print')) {
      const c = codex.apply(cfg, v);
      out(`Codex: ${c.changed ? 'now set up' : 'already set up'} in ${c.file}. Run \`codex\` (or open the Codex app) as usual; it needs no OpenAI sign-in.`);
      out('The lines it holds, if you want to add them to another Codex by hand:');
    } else out('Codex CLI: add this to ~/.codex/config.toml, then run `codex` as usual:');
    out('');
    out(`  model = "${cfg.models.openai}"`);
    out('  model_provider = "claude-nonstop"');
    out('');
    out('  [model_providers.claude-nonstop]');
    out('  name = "claude-nonstop"');
    out(`  base_url = "${url}/v1"`);
    out('  wire_api = "responses"');
    out(`  experimental_bearer_token = "${v.gatewayToken}"`);
    out('  requires_openai_auth = false');
  }
  if (show('cursor')) {
    out('');
    out('Cursor: Settings → Models → turn on "Override OpenAI Base URL" and enter');
    out(`  Base URL  ${url}/v1`);
    out(`  API key   ${v.gatewayToken}`);
    out("  (Cursor's own-key mode is a limited path: its Tab completions and some agent features stay off.)");
  }
  if (show('openai') || show('other')) {
    out('');
    out('Any other OpenAI-compatible tool:');
    out(`  OPENAI_BASE_URL=${url}/v1  OPENAI_API_KEY=${v.gatewayToken}`);
  }
  if (show('claude')) {
    out('');
    out('Claude Code and the Claude desktop app are set up by `claude-nonstop setup`; by hand:');
    out(`  ANTHROPIC_BASE_URL=${url}  ANTHROPIC_AUTH_TOKEN=${v.gatewayToken}`);
  }
  return 0;
}

// ---------------------------------------------------------------- desktop

// Sets the desktop app up through its documented managed settings and says what happened.
// The web page runs this with --quiet and reads only the exit code.
function setUpDesktop(quiet) {
  const cfg = config.load();
  const v = vault.loadWithTokens();
  const want = desktop.settings(cfg, v);
  const tell = quiet ? () => {} : out;
  if (process.env.CLAUDE_NONSTOP_DESKTOP_MANAGED === '0') return 'manual';
  // On Windows the settings are only registry values, so they're written even when the app
  // isn't found (a package installed somewhere unexpected), and it picks them up when it starts.
  if (!desktop.appInstalled() && process.platform !== 'win32') {
    tell("- The Claude desktop app isn't installed. Run `claude-nonstop desktop` after installing it (claude.com/download).");
    return 'missing';
  }
  if (desktop.applied(want)) {
    tell('- The Claude desktop app is set up. On its sign-in screen, pick the third-party option to run on your API keys, or Claude.ai for your subscription.');
    return 'done';
  }
  if (process.platform === 'darwin') {
    if (!desktop.macProfile(want)) return 'manual';
    tell('- Claude desktop app: System Settings just opened. Double-click "claude-nonstop for the Claude desktop app", click Install, then quit and reopen the app.');
    return 'profile';
  }
  if (system.apply({ hosts: false, desktopSettings: want }).desktop) {
    tell('- The Claude desktop app is set up. Quit and reopen it, then pick the third-party option on its sign-in screen to run on your API keys.');
    return 'done';
  }
  tell("! The Claude desktop app wasn't set up (the administrator prompt was declined). Run `claude-nonstop desktop` to try again.");
  return 'declined';
}

function desktopCommand(args = []) {
  ensureHome();
  const quiet = args.includes('--quiet');
  const outcome = setUpDesktop(quiet);
  if (outcome === 'done' || outcome === 'profile') return 0;
  if (quiet) return 1;
  const cfg = config.load();
  const v = vault.loadWithTokens();
  const file = desktop.write(cfg, v);
  out('');
  out(outcome === 'manual' ? 'To run the Claude desktop app on your API keys through claude-nonstop:' : 'To set it up by hand instead:');
  desktop.STEPS.forEach((step, i) => out(`  ${i + 1}. ${step}`));
  out(`  Gateway base URL  ${gatewayUrl(cfg)}`);
  out(`  Gateway API key   ${v.gatewayToken}`);
  out('  Auth scheme       Bearer');
  out(`  (also saved in ${file})`);
  return 0;
}

// Connectors for the desktop app in third-party mode, where its own Add button is hidden.
async function connectorsCommand(args = []) {
  const [sub, ...rest] = args;
  const cat = require('./connectorcatalog');
  // Run by the desktop app each time it connects to a connector that signs in with a token:
  // only the header JSON goes to stdout.
  if (sub === 'headers') {
    try {
      process.stdout.write(`${JSON.stringify(cat.headers(rest.filter((w) => w !== '--via-gateway').join(' '), { viaGateway: rest.includes('--via-gateway') }))}\n`);
      return 0;
    } catch (err) {
      say(err.message);
      return 1;
    }
  }
  ensureHome();
  const list = () => config.load().desktopConnectors || [];
  if (sub === 'add') {
    const noAuth = rest.includes('--no-oauth');
    const oauth = rest.includes('--oauth');
    const ti = rest.indexOf('--token');
    const token = ti >= 0 ? rest[ti + 1] : null;
    const words = rest.filter((a, i) => a !== '--no-oauth' && a !== '--oauth' && i !== ti && !(ti >= 0 && i === ti + 1));
    const url = words.find((w) => /^https?:\/\//i.test(w));
    const name = words.filter((w) => w !== url).join(' ');
    if (!name) {
      say('usage: claude-nonstop connectors add <catalog name>  |  connectors add <name> <https-url> [--token <token>] [--no-oauth]');
      return 1;
    }
    let entry;
    try {
      entry = url ? await cat.add({ name, url, token, noAuth, oauth }) : await cat.add({ slug: name, token });
    } catch (err) {
      say(err.code === 'needs-token' ? `${err.message} Add it with --token <token>.` : err.message);
      return 1;
    }
    const how = { oauth: 'you sign in to it in the app', none: 'no sign-in', gh: 'signs in with your GitHub CLI sign-in', token: 'signs in with your token' }[cat.describeAuth(entry, require('./vault').load())] || '';
    out(`Added the connector ${entry.name} (${entry.url})${how ? `: ${how}` : ''}.`);
  } else if (sub === 'remove') {
    const name = rest.join(' ');
    if (!cat.remove(name)) {
      say(`there is no connector called ${name || '""'}. \`claude-nonstop connectors\` lists them.`);
      return 1;
    }
    out(`Removed the connector ${name}.`);
  } else if (sub === 'catalog' || sub === 'search') {
    const q = rest.join(' ').toLowerCase();
    const hits = cat.catalog().filter((c) => !q || `${c.name} ${c.author} ${c.description} ${c.categories.join(' ')}`.toLowerCase().includes(q));
    for (const c of hits.slice(0, q ? 60 : 40)) out(`  ${c.name}${c.auth === 'token' ? '  (access token)' : c.auth === 'none' ? '  (no sign-in)' : ''}  ${c.description}`);
    out(hits.length ? `${hits.length} connector${hits.length === 1 ? '' : 's'}${hits.length > (q ? 60 : 40) ? ', search to narrow them down' : ''}. Add one with \`claude-nonstop connectors add <name>\`.` : 'No connector matches. Add any server by address: `claude-nonstop connectors add <name> <https-url>`.');
    return 0;
  } else {
    const all = list();
    const v = require('./vault').load();
    if (!all.length) out('No connectors yet. Browse them with `claude-nonstop connectors catalog [search]`, add one with `claude-nonstop connectors add <name>`.');
    const label = { oauth: '', none: '  (no sign-in)', gh: '  (GitHub CLI sign-in)', token: '  (access token)', 'token-missing': '  (needs an access token)' };
    for (const e of all) out(`  ${e.name}  ${e.url}${label[cat.describeAuth(e, v)] || ''}`);
    out('Connectors show in the Claude desktop app when it runs on your API keys. On Claude.ai sign-in, use its own Connectors page.');
    return 0;
  }
  if (setUpDesktop(false) === 'manual') out('Run `claude-nonstop desktop` to give the desktop app the new list.');
  return 0;
}

// ---------------------------------------------------------------- setup / service / shell

function optionValue(args, name) {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : undefined;
}

// Brings an older Claude Code up to the version that continues by itself after a usage
// limit, with Claude Code's own updater.
async function keepClaudeCurrent(bin) {
  const v = await claude.version(bin);
  if (!v || claude.atLeast(v)) return;
  out(`- Updating Claude Code ${v.join('.')}, so sessions continue by themselves after a usage limit...`);
  const r = await claude.capture(bin, ['update'], { timeoutMs: 300000 });
  const after = await claude.version(bin);
  if (after && claude.atLeast(after)) out(`- Claude Code is now ${after.join('.')}.`);
  else out(`! Couldn't update Claude Code (${(r.stderr || r.stdout).trim().split('\n').pop() || `exit ${r.code}`}). Run \`claude update\` to get automatic continue after limits.`);
}

async function setup(args = []) {
  const yes = args.includes('--yes') || args.includes('-y');
  ensureHome();
  const v = vault.loadWithTokens();
  out(`- Secrets are stored encrypted; the encryption key is in ${keystore.describe()}.`);
  const bin = claude.findClaude();
  if (!bin) out('! Claude Code was not found. Install it (https://code.claude.com/docs/en/setup), then run `claude-nonstop setup` again.');
  else await keepClaudeCurrent(bin);
  if (!args.includes('--no-system') && !process.env.CI) {
    // One admin prompt covers the short address and, on Windows and Linux, the desktop app.
    const desktopSettings = args.includes('--no-desktop') ? null : desktop.settings(config.load(), v);
    const done = system.apply({ hosts: !args.includes('--no-hosts'), desktopSettings });
    if (done.hosts) {
      const secure = tls.setup();
      out(`- The web page is at ${secure ? 'https' : 'http'}://${hostsfile.PRIMARY} (also ${hostsfile.NAMES[1]})${secure ? ', with a certificate this computer trusts' : ''}.`);
    } else {
      out(`- The web page is at http://${FRIENDLY_HOST}. For the short address ${hostsfile.PRIMARY}, run \`claude-nonstop setup\` again and allow the change.`);
    }
    if (desktopSettings) setUpDesktop(false);
  }
  if (!args.includes('--no-native')) {
    const native = require('./native');
    const r = await native.ensure();
    const has = native.status();
    if (has.notch || has.app) out(`- ${has.notch && has.app ? 'The notch, the taskbar widget and the app window are' : has.notch ? 'The notch and the taskbar widget are' : 'The app window is'} installed. Change or switch them off under Settings.`);
    if (!r.ok) out(`! ${r.why}`);
  }
  if (!args.includes('--no-service')) {
    try {
      out(`- The gateway starts whenever you log in: ${service.install()}`);
    } catch (err) {
      out(`! Couldn't set the gateway to start at login (${err.message}). \`claude-nonstop ui\` starts it when needed.`);
    }
  }
  desktop.write(config.load(), v);
  const plugins = marketplace.ensure();
  if (plugins === 'added') out("- Anthropic's plugin marketplace is listed in Claude Code's settings, so plugins work the same in the desktop app.");
  else if (plugins === 'unreadable') out(`! ${marketplace.settingsFile()} isn't valid JSON, so Anthropic's plugin marketplace wasn't added. Fix the file and run \`claude-nonstop setup\` again.`);
  if (!args.includes('--no-shell')) {
    if (yes || (await prompt.confirm('Make plain `claude` go through claude-nonstop in your terminals?', true))) {
      try {
        const changed = shell.install({ binDir: optionValue(args, '--bin-dir') });
        out(`- Plain \`claude\` now goes through claude-nonstop (updated ${changed.join(', ') || 'nothing'}). Open a new terminal to use it.`);
      } catch (err) {
        out(`! Couldn't set up the \`claude\` shortcut: ${err.message}. Use \`claude-nonstop\` in place of \`claude\`.`);
      }
    }
  }
  const wired = clients.apply(config.load(), v);
  if (wired.ok) out('- Claude Code in the terminal, VS Code, and Cursor sends its requests through the local gateway.');
  else out(`! Couldn't point Claude Code at the gateway (${wired.reason}). Fix ${clients.settingsFile()} and run \`claude-nonstop setup\` again.`);
  if (wired.permissionChanged) out('- Running as root, so bypass-permissions mode was turned off. Claude Code refuses to start in that mode as root.');
  if (codex.installed()) {
    try {
      const c = codex.apply(config.load(), v);
      out(`- Codex (the \`codex\` command and the Codex app) sends its requests through the local gateway too, so it needs no OpenAI sign-in (${c.file}).`);
    } catch (err) {
      out(`! Couldn't point Codex at the gateway: ${err.message}. Run \`claude-nonstop connect codex\` to see the lines to add by hand.`);
    }
  }
  out('');
  out('Next: add your subscription accounts and API keys in the web UI.');
  if (!args.includes('--no-open')) return ui([]);
  out('Open it any time with `claude-nonstop ui`.');
  return 0;
}

function serviceCommand([sub] = []) {
  if (sub === 'install') {
    out(`The gateway now starts whenever you log in: ${service.install()}`);
    return 0;
  }
  if (sub === 'uninstall') {
    service.uninstall();
    out('The gateway no longer starts at login, and has been stopped.');
    return 0;
  }
  out(service.status().installed ? 'The gateway starts at login.' : "The gateway doesn't start at login. Turn it on with `claude-nonstop service install`.");
  return 0;
}

function shellCommand(args = []) {
  const [sub] = args;
  if (sub === 'install') {
    const changed = shell.install({ binDir: optionValue(args, '--bin-dir') });
    out(`Plain \`claude\` now goes through claude-nonstop (updated ${changed.join(', ') || 'nothing'}). Open a new terminal to use it.`);
    return 0;
  }
  if (sub === 'uninstall') {
    shell.uninstall();
    out('Plain `claude` is back to normal in new terminals.');
    return 0;
  }
  out(shell.status().installed ? 'Plain `claude` goes through claude-nonstop.' : 'Plain `claude` runs Claude Code directly. Change that with `claude-nonstop shell install`.');
  return 0;
}

// ---------------------------------------------------------------- update

async function updateCommand() {
  let result;
  try {
    result = await require('./update').checkAndInstall();
  } catch (err) {
    say(`couldn't update: ${causes.plain(err, 'GitHub').replace(/\.$/, '')}. You're still on ${require('../package.json').version}.`);
    return 1;
  }
  if (!result.updated) {
    out(result.note || `claude-nonstop ${result.version} is the latest version.`);
    return 0;
  }
  out(`Updated claude-nonstop ${result.from} → ${result.version}.`);
  if (service.status().installed) {
    try {
      service.install();
      out('The gateway restarted on the new version.');
    } catch (err) {
      say(`the gateway didn't restart (${err.message}); it picks up the new version at your next login.`);
    }
  }
  return 0;
}

// ---------------------------------------------------------------- uninstall / reset

function removeData() {
  keystore.removeMasterKey();
  const own = ['claude-version.json', 'clients.json', 'codex.json', 'imports.json', 'imports-seen.json', 'merges.json'].map((name) => path.join(paths.HOME, name));
  for (const file of [paths.VAULT, paths.CONFIG, paths.STATE, paths.SERVER, paths.SSH_STATUS, paths.DESKTOP_CONFIG, paths.LOG, `${paths.LOG}.1`, paths.GATEWAY_LOG, ...own]) {
    fs.rmSync(file, { force: true });
  }
  for (const dir of [paths.PROFILES, ...['run', 'bridge', 'shims'].map((name) => path.join(paths.HOME, name))]) fs.rmSync(dir, { recursive: true, force: true });
}

async function uninstall(args = []) {
  const purge = args.includes('--purge');
  service.uninstall();
  out('- The gateway is stopped and no longer starts at login.');
  if (await require('./native').remove()) out('- The notch, the taskbar widget and the app window are closed and deleted.');
  shell.uninstall();
  out('- Plain `claude` runs Claude Code directly again (in new terminals).');
  if (clients.remove().ok) out('- Claude Code in the terminal, VS Code, and Cursor no longer uses the local gateway.');
  if (codex.remove().changed) out('- Codex no longer uses the local gateway; its earlier model settings are back.');
  if (system.remove().hosts) out(`- The short address ${hostsfile.PRIMARY} and the desktop app's settings are removed from this computer.`);
  else out(`! Couldn't remove the ${hostsfile.PRIMARY} lines from ${hostsfile.hostsPath()} (it needs administrator rights). They're harmless; delete them by hand if you like.`);
  tls.uninstall();
  out('- The local certificate is deleted and no longer trusted.');
  if (process.platform === 'darwin' && fs.existsSync(desktop.PROFILE)) {
    out('- To undo the desktop app setup, remove "claude-nonstop for the Claude desktop app" in System Settings → General → Device Management.');
    fs.rmSync(desktop.PROFILE, { force: true });
  }
  if (purge) {
    const bin = claude.findClaude();
    for (const account of config.load().accounts.filter((a) => a.kind === 'profile')) {
      try {
        await accounts.remove(account, bin);
      } catch {}
    }
    removeData();
    out('- Your saved keys, accounts and settings are deleted.');
  }
  // Installed by install.sh / install.ps1: remove the app and its launcher too.
  const appDir = path.join(paths.HOME, 'app');
  // The Node.js the installer brought. It's running this very command.
  const runtime = path.join(paths.HOME, 'runtime');
  if (paths.installed()) {
    if (process.platform === 'win32') {
      const binDir = path.join(paths.HOME, 'bin');
      try {
        require('./winpath').removeFromUserPath(binDir);
      } catch {}
      // claude-nonstop.cmd is still running this command, and cmd.exe complains if the file
      // disappears under it, so the folders are removed a moment after this process exits.
      const line = `ping -n 3 127.0.0.1 >nul & rmdir /s /q "${appDir}" & rmdir /s /q "${binDir}" & rmdir /s /q "${runtime}"${purge ? ` & rmdir "${paths.HOME}"` : ''}`;
      spawn(process.env.comspec || 'cmd.exe', ['/d', '/s', '/c', `"${line}"`], {
        detached: true,
        stdio: 'ignore',
        windowsHide: true,
        windowsVerbatimArguments: true,
      }).unref();
    } else {
      fs.rmSync(path.join(os.homedir(), '.local', 'bin', 'claude-nonstop'), { force: true });
      fs.rmSync(appDir, { recursive: true, force: true });
      fs.rmSync(runtime, { recursive: true, force: true });
    }
    out('- The claude-nonstop app is removed.');
  } else {
    out('- Installed with npm? Finish with: npm uninstall -g @umer-jahangier/claude-nonstop');
  }
  if (purge) {
    try {
      fs.rmdirSync(paths.HOME); // only succeeds once nothing is left in it
    } catch {}
  } else {
    out(`Your saved keys are still in ${paths.HOME} (encrypted). \`claude-nonstop uninstall --purge\` deletes them.`);
  }
  return 0;
}

async function reset(args = []) {
  if (!args.includes('--yes') && !(await prompt.confirm('Delete every saved API key and start a fresh vault? (accounts stay signed in)', false))) return 0;
  keystore.removeMasterKey();
  for (const file of [paths.VAULT, paths.STATE, paths.DESKTOP_CONFIG]) fs.rmSync(file, { force: true });
  vault.loadWithTokens();
  out('Started a fresh vault. Add your API keys again with `claude-nonstop ui`. The desktop app needs the new file from `claude-nonstop desktop`.');
  return 0;
}

// ---------------------------------------------------------------- ssh

// Servers the desktop app's SSH sessions can use (ssh.js explains the tunnel).
function sshCommand([sub, host] = []) {
  ensureHome();
  const ssh = require('./ssh');
  if (!sub || sub === 'list') {
    const cfg = config.load();
    if (!cfg.sshHosts.length) {
      out('No servers set up for SSH sessions. Add one with `claude-nonstop ssh add <host>`.');
      return 0;
    }
    const live = readJson(paths.SSH_STATUS, { tunnels: [] }).tunnels;
    out(`The desktop app reaches the gateway at ${ssh.gatewayUrl(cfg)}, on this computer and through a tunnel on:`);
    for (const h of cfg.sshHosts) {
      const t = live.find((x) => x.host === h);
      out(`  ${h}  ${t ? (t.state === 'up' ? 'tunnel up' : t.state === 'down' ? `tunnel down: ${t.why}` : 'connecting') : 'tunnel not open (is the gateway running?)'}`);
    }
    return 0;
  }
  if ((sub !== 'add' && sub !== 'remove') || !host) {
    out('Usage: claude-nonstop ssh [add|remove] <host>');
    return 1;
  }
  if (!ssh.validHost(host)) {
    out(`! ${host} isn't a host name ssh can use.`);
    return 1;
  }
  if (sub === 'add') {
    if (!ssh.available()) {
      out('! The gateway needs its HTTPS certificate and the claude.nonstop name first: run `claude-nonstop setup`.');
      return 1;
    }
    out(`Setting up ${host}: the claude.nonstop name and the gateway's certificate authority…`);
    const r = ssh.prepare(host);
    if (!r.ok) {
      out(`! ${host} wasn't set up: ${r.why}.`);
      return 1;
    }
    config.update((cfg) => {
      if (!cfg.sshHosts.includes(host)) cfg.sshHosts.push(host);
    });
    out(`- ${host} is set up. The gateway keeps a tunnel open to it while it runs.`);
  } else {
    const r = ssh.unprepare(host);
    if (!r.ok) out(`! ${host} couldn't be cleaned up (${r.why}); it's removed here anyway.`);
    config.update((cfg) => {
      cfg.sshHosts = cfg.sshHosts.filter((h) => h !== host);
    });
    out(`- ${host} is removed.`);
  }
  // The gateway URL the desktop app needs changes with the first host added or the last removed.
  desktop.write(config.load(), vault.loadWithTokens());
  setUpDesktop(false);
  return 0;
}

// ---------------------------------------------------------------- cloud sessions

// Each Claude account's cloud sessions, and bringing them to this computer (cloudsessions.js).
async function sessionsCommand([sub, ...rest] = []) {
  ensureHome();
  if (sub === 'chats' || sub === 'merge') return chatsCommand(sub, rest);
  const ref = rest[0];
  const cloud = require('./cloudsessions');
  const all = cloud.importable();
  const picked = ref && !['all', '--all'].includes(ref) ? pickItem(config.load().accounts, ref, 'account') : null;
  const chosen = picked ? [picked] : all.filter((a) => a.enabled !== false);
  if (!sub || sub === 'list') {
    for (const a of chosen) {
      if (accounts.isChatgpt(a)) {
        out(`  ${a.label}: ChatGPT account; \`sessions import\` brings its Codex cloud tasks here`);
        continue;
      }
      try {
        const list = await cloud.survey(a);
        const brought = list.filter((s) => s.imported).length;
        out(`  ${a.label}: ${list.length} cloud session${list.length === 1 ? '' : 's'}${brought ? `, ${brought} brought here` : ''}`);
        for (const s of list.slice(0, 8)) out(`      ${s.imported ? (s.imported.upToDate ? '✓' : '↻') : '·'} ${s.title}${s.repo ? `  (${s.repo.url})` : ''}`);
        if (list.length > 8) out(`      … and ${list.length - 8} more`);
      } catch (err) {
        out(`  ${a.label}: ${causes.plain(err, 'Its cloud sessions')}`);
      }
    }
    out('');
    out('Bring them here with `claude-nonstop sessions import` (one account: `claude-nonstop sessions import <n>`).');
    return 0;
  }
  if (sub !== 'import') {
    out('Usage: claude-nonstop sessions [import] [account]');
    return 1;
  }
  let failed = 0;
  const total = { brought: 0, here: 0 };
  const chosenResults = [];
  for (const a of chosen) {
    out(`${a.label}:`);
    try {
      const results = await cloud.importAny(a, { onProgress: (p) => process.stdout.write(`\r  reading ${p.index + 1} of ${p.total}…`.padEnd(40)) });
      process.stdout.write('\r'.padEnd(42) + '\r');
      for (const r of results) {
        if (r.outcome === 'imported' || r.outcome === 'updated') out(`  ${r.outcome === 'updated' ? '↻' : '+'} ${r.title} → ${r.folder}`);
        else if (r.outcome === 'failed') {
          failed++;
          out(`  ! ${r.title}: ${r.why}`);
        }
      }
      chosenResults.push(results);
      const n = (k) => results.filter((r) => r.outcome === k).length;
      total.brought += n('imported') + n('updated');
      total.here += n('already here') + n('up to date');
      if (!results.length) out(`  no ${accounts.isChatgpt(a) ? 'Codex cloud threads or tasks' : 'cloud sessions'} on this account.`);
      else out(`  ${n('imported') + n('updated')} brought here, ${n('already here') + n('up to date')} already here, ${n('empty')} empty${n('failed') ? `, ${n('failed')} failed` : ''}.`);
    } catch (err) {
      failed++;
      out(`  ${err.message}`);
    }
  }
  if (chosen.length > 1) out(`All accounts: ${total.brought} brought here, ${total.here} already here${failed ? `, ${failed} problem${failed === 1 ? '' : 's'} above` : ''}.`);
  out('Open them with `claude --resume` in the folder shown.');
  const codex = chosenResults.reduce((n, r) => n + ((r.codex && r.codex.imported) || 0), 0);
  if (codex) out(`Codex has them too: ${codex} chat${codex === 1 ? '' : 's'} added to Codex (open with \`codex resume\`, or in the Codex app).`);
  if (total.brought && process.stdout.isTTY && require('./cloudsessions').openDesktopImport()) out('Opened the Claude desktop app\'s Import page: choose Cowork & Code there to add them to its sidebar.');
  else out('In the Claude desktop app: Settings > Import & export > Cowork & Code adds them to its sidebar.');
  return failed ? 1 : 0;
}

// `sessions chats [search]` lists the chats on this computer, numbered;
// `sessions merge <into> <chat> <chat>…` merges them: <into> is a chat's number (or id) to continue,
// or `new` for a new chat (in the first chat's folder, or --folder <path>); --title <name> names it.
async function chatsCommand(sub, args) {
  const merge = require('./merge');
  const opt = (name) => {
    const i = args.indexOf(name);
    if (i < 0) return undefined;
    const v = args[i + 1];
    args.splice(i, 2);
    return v;
  };
  const folder = opt('--folder');
  const title = opt('--title');
  const chats = merge.listChats();
  if (sub === 'chats') {
    const q = args.join(' ').toLowerCase();
    let shown = 0;
    chats.forEach((c, i) => {
      if (q && !`${c.title} ${c.folder} ${c.source}`.toLowerCase().includes(q)) return;
      if (shown++ >= 200) return;
      out(`  ${String(i + 1).padStart(3)}  ${c.title.slice(0, 70)}  (${c.source}, ${c.updatedAt.slice(0, 10)})`);
      out(`       ${c.folder}`);
    });
    if (!shown) out('  No chats match.');
    out('');
    out('Merge with `claude-nonstop sessions merge <into> <chat> <chat>…`: <into> is a chat number to continue, or `new`.');
    return 0;
  }
  const pick = (ref) => {
    if (/^\d+$/.test(ref) && chats[Number(ref) - 1]) return chats[Number(ref) - 1].id;
    const c = chats.find((x) => x.id === ref || x.id.endsWith(`/${ref}.jsonl`));
    if (!c) throw new Error(`no chat "${ref}" (see claude-nonstop sessions chats)`);
    return c.id;
  };
  const [into, ...from] = args;
  if (!into || !from.length) {
    out('Usage: claude-nonstop sessions merge <into|new> <chat> <chat>… [--folder <path>] [--title <name>]');
    return 1;
  }
  try {
    const target = into === 'new' ? null : pick(into);
    const sources = from.map(pick);
    const m = merge.mergeChats({ target, sources: target ? sources : sources, folder, title });
    const codex = await merge.shareMerged(m);
    out(`Merged ${m.sources.length + (target ? 1 : 0)} chats into "${m.title}".`);
    out(`  Open it with \`claude --resume\` in ${m.folder}${codex ? ', or in Codex (codex resume)' : ''}.`);
    if (process.stdout.isTTY && require('./cloudsessions').openDesktopImport()) out("  Opened the Claude desktop app's Import page: Cowork & Code adds it there.");
    return 0;
  } catch (err) {
    say(err.message);
    return 1;
  }
}

module.exports = {
  connect: connectCommand,
  serve,
  ui,
  status,
  keys: keysCommand,
  accounts: accountsCommand,
  move: moveCommand,
  pause: (args) => pauseCommand(true, args),
  resume: (args) => pauseCommand(false, args),
  desktop: desktopCommand,
  connectors: connectorsCommand,
  ssh: sshCommand,
  sessions: sessionsCommand,
  setup,
  service: serviceCommand,
  shell: shellCommand,
  update: updateCommand,
  uninstall,
  reset,
};
