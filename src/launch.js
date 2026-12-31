'use strict';

// Starting Claude Code on the first subscription account with usage left, then on
// API keys: through the local gateway when it's running (keys switch mid-request),
// otherwise through Claude Code's apiKeyHelper (keys switch every couple of minutes).
// Interactive sessions are then supervised (supervise.js): when a line runs out mid-way,
// the same conversation moves on to the next line and carries on by itself.

const paths = require('./paths');
const config = require('./config');
const vault = require('./vault');
const keys = require('./keys');
const relay = require('./relay');
const accounts = require('./accounts');
const state = require('./state');
const causes = require('./causes');
const link = require('./link');
const claude = require('./claude');
const supervise = require('./supervise');
const { request } = require('./http');
const { KEYS_HEADER, LINE_HEADER } = require('./gateway');
const { log, ensureHome } = require('./files');

// Claude Code subcommands that don't start a session run as-is, with no account picking.
const PASSTHROUGH = new Set([
  'agents',
  'auth',
  'auto-mode',
  'doctor',
  'gateway',
  'install',
  'mcp',
  'plugin',
  'plugins',
  'project',
  'setup-token',
  'ultrareview',
  'update',
  'upgrade',
]);
const INFO_FLAGS = new Set(['-v', '--version', '-h', '--help']);

const say = (message) => process.stderr.write(`claude-nonstop: ${message}\n`);

const startsSession = (args) => !(PASSTHROUGH.has(args[0]) || args.some((a) => INFO_FLAGS.has(a)));

function minutesAgo(at) {
  const m = Math.max(0, Math.round((Date.now() - at) / 60000));
  return m === 0 ? 'just now' : `${m} min ago`;
}

const originOf = (url) => new URL(url).origin;
const gatewayUrl = (cfg) => `http://127.0.0.1:${cfg.port}`;

async function gatewayRunning(cfg) {
  const r = await request(`${gatewayUrl(cfg)}/health`, { timeoutMs: 1000 });
  if (r.status !== 200) return false;
  try {
    return JSON.parse(r.body).name === 'claude-nonstop';
  } catch {
    return false;
  }
}

function shellQuote(s) {
  return process.platform === 'win32' ? `"${s}"` : `'${String(s).replace(/'/g, `'\\''`)}'`;
}

// The command Claude Code runs to get a key: this same program, in key-helper mode.
function helperCommand() {
  return `${shellQuote(process.execPath)} ${shellQuote(paths.APP_SCRIPT)} key-helper`;
}

const lower = (s) => s[0].toLowerCase() + s.slice(1);

// Whether an account can be used: 'yes', 'no', or 'unknown' when the check itself couldn't be
// made (no connection, or the service has problems). A recent limit is trusted for a while
// instead of asking again.
async function hasUsage(account, cfg, bin) {
  const recent = accounts.setAside(account, cfg);
  if (recent) {
    say(`${causes.sentence(causes.fromAccount(account, recent))} (checked ${minutesAgo(recent.at)})`);
    return 'no';
  }
  say(`checking ${account.label}...`);
  const result = await accounts.probe(account, bin);
  if (result.ok) return 'yes';
  if (result.kind === 'connection' || result.kind === 'server') {
    log(`launch: ${account.label} couldn't be checked: ${result.reason}`);
    return 'unknown';
  }
  say(causes.sentence(causes.fromAccount(account, result)));
  return 'no';
}

const keyNames = (list) => list.map((k) => `"${k.label}"`).join(', ');

// The first line a session starts on, walking your relay order: an account with usage left,
// or a group of keys that aren't all used up. `--sub` skips keys and `--api` skips accounts.
// When nothing has usage right now, the session still starts on the first line, so it can
// carry on by itself the moment something frees up. The same when there's no connection: the
// session starts on the first line that isn't known to be out, and no line is passed over for it.
async function firstLine(cfg, bin, mode) {
  const all = relay.groups(cfg, vault.load().keys);
  const relayed = all.filter((g) => (g.kind === 'account' ? mode !== 'api' : mode !== 'sub'));
  if (!relayed.length) {
    if (mode === 'sub') say('no subscription account is on. Turn one on in `claude-nonstop ui`.');
    else if (!vault.load().keys.length) say('no API keys saved yet. Add some with `claude-nonstop ui` (or `claude-nonstop keys add`).');
    else say('every line is paused. Turn one back on in `claude-nonstop ui`.');
    return null;
  }
  for (const g of relayed) {
    if (g.kind === 'account') {
      const usage = await hasUsage(g.account, cfg, bin);
      if (usage === 'yes') {
        say(`using ${g.account.label} (subscription)`);
        return g;
      }
      if (usage === 'unknown') {
        const service = causes.nameOf(g.account);
        const works = await link.internetWorks([originOf(cfg.upstream)]);
        say(`${lower(causes.connectionText({ kind: works ? 'service' : 'internet', service }, { waiting: false }))} Starting on ${g.account.label} anyway: it carries on when ${works ? `${service} answers` : "you're back online"}.`);
        return g;
      }
    } else if (g.keys.some((k) => !state.isCoolingDown(k.id, cfg.cooldownMinutes))) {
      return g;
    } else {
      for (const k of g.keys) say(causes.sentence(causes.fromKey(k, state.load().keys[k.id])));
    }
  }
  if (mode === 'sub') {
    say('none of your accounts has usage left right now. See when they are back with `claude-nonstop status`.');
    return null;
  }
  if (relayed.every((g) => g.kind === 'keys')) {
    say('none of your API keys works right now. Add credit to one, or add another with `claude-nonstop ui`.');
    return null;
  }
  const first = relayed.find((g) => g.kind === 'account');
  say(`nothing has usage left right now, so this session starts on ${first.account.label} and carries on by itself as soon as a line frees up`);
  return first;
}

// The environment (and settings) that run Claude Code on a line, or null if it can't be used.
async function prepareLine(line, cfg, first) {
  if (line.kind === 'account' && accounts.notClaude(line.account)) {
    // A ChatGPT or Gemini account has no Claude Code sign-in of its own: the session goes
    // through the gateway, which sends its requests out on that account (as Codex, or to
    // Gemini Code Assist).
    const { account } = line;
    if (!(await gatewayRunning(cfg))) {
      say(`the gateway isn't running, which a session on ${account.label} (${accounts.serviceName(account)}) needs. Start it with \`claude-nonstop service install\`.`);
      return null;
    }
    const v = vault.loadWithTokens();
    const env = { ...process.env };
    delete env.ANTHROPIC_API_KEY;
    env.ANTHROPIC_BASE_URL = gatewayUrl(cfg);
    env.ANTHROPIC_AUTH_TOKEN = v.gatewayToken;
    const header = `${LINE_HEADER}: account:${account.id}`;
    env.ANTHROPIC_CUSTOM_HEADERS = env.ANTHROPIC_CUSTOM_HEADERS ? `${env.ANTHROPIC_CUSTOM_HEADERS}\n${header}` : header;
    if (first) say(`using ${account.label} (${accounts.serviceName(account)}) through the local gateway, answering as ${(cfg.models && cfg.models[account.provider]) || require('./providers').byId(account.provider).defaultModel}`);
    log(`launch: ${account.label} (${accounts.serviceName(account)}) through the gateway`);
    state.setCurrent(account.label);
    state.setInUse(`account:${account.id}`);
    return { env };
  }
  if (line.kind === 'account') {
    const { account } = line;
    log(`launch: ${account.label}`);
    state.setCurrent(account.label);
    state.setInUse(`account:${account.id}`);
    if (account.kind === 'profile') accounts.syncSharedFiles(account.configDir);
    return { env: accounts.env(account) };
  }
  const v = vault.loadWithTokens();
  // The group as it is now: keys removed or paused since the session started are left out.
  const ids = new Set(line.keys.map((k) => k.id));
  const group = relay.keyOrder(cfg, v.keys).filter((k) => ids.has(k.id));
  if (!group.length) {
    say('those API keys were paused or removed. Turn one back on in `claude-nonstop ui`.');
    return null;
  }
  const env = { ...process.env };
  delete env.ANTHROPIC_API_KEY;
  delete env.ANTHROPIC_AUTH_TOKEN;
  if (await gatewayRunning(cfg)) {
    env.ANTHROPIC_BASE_URL = gatewayUrl(cfg);
    env.ANTHROPIC_AUTH_TOKEN = v.gatewayToken;
    // Claude Code sends these headers with every request (a documented setting); the
    // gateway uses only the keys named here, in your order.
    const header = `${KEYS_HEADER}: ${group.map((k) => k.id).join(',')}`;
    env.ANTHROPIC_CUSTOM_HEADERS = env.ANTHROPIC_CUSTOM_HEADERS ? `${env.ANTHROPIC_CUSTOM_HEADERS}\n${header}` : header;
    if (first) say(`using API key${group.length > 1 ? 's' : ''} ${keyNames(group)} through the local gateway${group.length > 1 ? ' (it switches between them mid-session)' : ''}`);
    log(`launch: API keys ${keyNames(group)} through the gateway`);
    state.setCurrent(`API key: ${group[0].label}`);
    state.setInUse(`key:${group[0].id}`);
    return { env };
  }
  // Without the gateway Claude Code gets the key itself, and it takes only Claude keys.
  const claudeKeys = group.filter((k) => (k.provider || 'anthropic') === 'anthropic');
  if (!claudeKeys.length) {
    say(`${keyNames(group)} ${group.length > 1 ? 'are' : 'is'} not a Claude key, so ${group.length > 1 ? 'they' : 'it'} work${group.length > 1 ? '' : 's'} only through the gateway, which isn't running. Start it with \`claude-nonstop service install\`.`);
    return null;
  }
  const entry = await keys.pick(claudeKeys, cfg);
  if (!entry) {
    for (const k of claudeKeys) say(causes.sentence(causes.fromKey(k, state.load().keys[k.id])));
    return null;
  }
  if (first) say(`using API key "${entry.label}"`);
  log(`launch: API key "${entry.label}" through the key helper`);
  env.CLAUDE_CODE_API_KEY_HELPER_TTL_MS = String(cfg.helperTtlMs);
  env.CLAUDE_NONSTOP_KEYS = claudeKeys.map((k) => k.id).join(',');
  return { env, settings: { apiKeyHelper: helperCommand() } };
}

async function launch(args, { mode = 'auto' } = {}) {
  const bin = claude.findClaude();
  if (!bin) {
    say("can't find Claude Code (the `claude` command). Install it from https://code.claude.com/docs/en/setup");
    return 1;
  }
  if (!startsSession(args)) return claude.runInteractive(bin, args, process.env);
  ensureHome();
  const cfg = config.load();
  const line = await firstLine(cfg, bin, mode);
  if (!line) return 1;
  let first = true;
  const prepare = async (l) => {
    const prepared = await prepareLine(l, cfg, first);
    first = false;
    return prepared;
  };
  if (supervise.supervisable(args)) return supervise.run({ bin, args, cfg, mode, line, prepare });
  const prepared = await prepare(line);
  if (!prepared) return 1;
  const launched = prepared.settings ? ['--settings', JSON.stringify(prepared.settings), ...args] : args;
  return claude.runInteractive(bin, claude.withoutRootBypass(launched), prepared.env);
}

// apiKeyHelper mode: print the first working key and nothing else (Claude Code rejects
// a helper that prints anything besides the key). Problems go to the log file.
async function keyHelper() {
  try {
    const cfg = config.load();
    // A session names the group of keys it runs on; Claude Code passes its environment on.
    const named = (process.env.CLAUDE_NONSTOP_KEYS || '').split(',').filter(Boolean);
    const order = relay.keyOrder(cfg, vault.load().keys);
    const entry = await keys.pick(named.length ? order.filter((k) => named.includes(k.id)) : order, cfg);
    if (!entry) {
      log('key helper: no working API key left');
      return 1;
    }
    process.stdout.write(`${entry.key}\n`);
    return 0;
  } catch (err) {
    log(`key helper failed: ${err.message}`);
    return 1;
  }
}

module.exports = { launch, keyHelper, firstLine, prepareLine, startsSession, helperCommand, gatewayRunning, gatewayUrl };
