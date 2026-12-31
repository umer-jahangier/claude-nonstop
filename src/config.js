'use strict';

// Non-secret settings, editable in the web UI. Accounts here are only a label and a
// Claude Code config folder; their logins stay in Claude Code's own credential store.

const paths = require('./paths');
const { readJson, writeJson } = require('./files');

const DEFAULTS = {
  port: 43117,
  cooldownMinutes: 30, // a used-up key is re-checked after this long, in case you topped it up
  accountRecheckMinutes: 10, // an account that hit its limit is skipped this long before re-checking
  helperTtlMs: 120000, // how often a CLI session without the gateway asks for a key again
  probeModel: 'claude-haiku-5-5', // cheapest model, used for the 1-token key checks
  upstream: 'https://api.anthropic.com',
  sleeps: false, // the gateway stops after 10 quiet minutes, and the notch wakes it (rest.js)
  autoUpdate: true, // the gateway installs new releases by itself
  desktopSsh: true, // the desktop app's SSH sessions (sshHostAllowlist ['*']); off sets []
  desktopStrictSandbox: false, // keep the desktop app's Code sessions to an allowlist of sites
  desktopConnectors: [], // MCP servers the desktop app lists as connectors in third-party mode
  desktopAccount: 'default', // the account the desktop app signs in to with Claude.ai
  desktopAlerts: true, // say when to switch the desktop app between that account and API keys
  // The model a line answers with when the request asked for one from the other service.
  models: { anthropic: 'claude-sonnet-5-5', openai: 'gpt-5.5', gemini: 'gemini-3.1-pro-preview' },
  // The effort each kind of line thinks at, set in Settings; '' leaves the tool's own.
  efforts: { anthropic: '', openai: '', gemini: '' },
  modelAliases: {}, // requested model name -> the one to use, applied before the family check
  // The desktop app's SSH sessions reach the gateway through a reverse tunnel: on each host
  // named here, the server's 127.0.0.1:sshTunnelPort leads back to this computer's (ssh.js).
  sshTunnelPort: 43118,
  sshHosts: [],
  // The notch at the screen's edge and the taskbar widget (native/spec/live-state.md).
  notch: { on: true, edge: 'top', at: 0.5, size: 'icons', numbers: false, over: 'shrink', open: 'hover', hiddenUntil: null },
  widget: { on: false, look: 'duo', numbers: false, popUp: true, click: 'panel', side: 'right', tray: false },
};

// What each notch and widget setting may be.
const oneOf = (...list) => (v) => list.includes(v);
const flag = (v) => typeof v === 'boolean';
const ALLOWED = {
  notch: {
    on: flag,
    edge: oneOf('top', 'left', 'right', 'bottom'),
    at: (v) => typeof v === 'number' && v >= 0 && v <= 1,
    size: oneOf('icons', 'thin'),
    numbers: flag,
    over: oneOf('shrink', 'stay', 'hide'),
    open: oneOf('hover', 'click'),
    hiddenUntil: (v) => v === null || (Number.isInteger(v) && v > 0),
  },
  widget: {
    on: flag,
    look: oneOf('duo', 'all', 'one'),
    numbers: flag,
    popUp: flag,
    click: oneOf('panel', 'app'),
    side: oneOf('left', 'right'),
    tray: flag,
  },
};
// The settings of one part with the changes in `body` that make sense. Throws on one that doesn't.
function changed(part, before, body) {
  const out = { ...before };
  for (const [name, value] of Object.entries(body)) {
    const allowed = ALLOWED[part][name];
    if (!allowed || !allowed(value)) throw new Error(`That isn't a ${part} setting: ${String(name).slice(0, 40)}.`);
    out[name] = value;
  }
  return out;
}
const clean = (part, saved) => {
  const out = { ...DEFAULTS[part] };
  for (const [name, value] of Object.entries(saved && typeof saved === 'object' ? saved : {})) if (ALLOWED[part][name] && ALLOWED[part][name](value)) out[name] = value;
  return out;
};

const DEFAULT_ACCOUNT = { id: 'default', label: 'Main account', kind: 'default', enabled: true };

function load() {
  const saved = readJson(paths.CONFIG, {});
  const cfg = { ...DEFAULTS, ...saved };
  cfg.models = { ...DEFAULTS.models, ...(saved.models || {}) };
  cfg.efforts = { ...DEFAULTS.efforts, ...(saved.efforts || {}) };
  cfg.notch = clean('notch', saved.notch);
  cfg.widget = clean('widget', saved.widget);
  cfg.sshHosts = Array.isArray(saved.sshHosts) ? saved.sshHosts : [];
  cfg.accounts = Array.isArray(saved.accounts) && saved.accounts.length ? saved.accounts : [{ ...DEFAULT_ACCOUNT }];
  if (process.env.CLAUDE_NONSTOP_PORT) cfg.port = Number(process.env.CLAUDE_NONSTOP_PORT);
  if (process.env.CLAUDE_NONSTOP_UPSTREAM) cfg.upstream = process.env.CLAUDE_NONSTOP_UPSTREAM;
  cfg.upstream = cfg.upstream.replace(/\/+$/, '');
  return cfg;
}

function save(cfg) {
  const saved = readJson(paths.CONFIG, {});
  const out = { ...cfg };
  // Values that came from environment overrides are not written back.
  if (process.env.CLAUDE_NONSTOP_PORT) out.port = saved.port ?? DEFAULTS.port;
  if (process.env.CLAUDE_NONSTOP_UPSTREAM) out.upstream = saved.upstream ?? DEFAULTS.upstream;
  writeJson(paths.CONFIG, out);
}

function update(change) {
  const cfg = load();
  const result = change(cfg);
  save(cfg);
  return result;
}

module.exports = { DEFAULTS, changed, load, save, update };
