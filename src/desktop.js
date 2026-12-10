'use strict';

// The Claude desktop app runs on your subscription accounts and API keys through
// claude-nonstop's gateway in its third-party mode (gateway.js walks your order), and its
// sign-in screen keeps a plain Claude.ai sign-in one click away. Anthropic documents where the app reads that mode's settings
// (claude.com/docs/third-party/claude-desktop/configuration-format):
//   Windows  registry policy, HKLM\SOFTWARE\Policies\Claude      (written in the admin prompt)
//   Linux    /etc/claude-desktop/managed-settings.json, root-owned (written in the admin prompt)
//   macOS    a configuration profile for com.anthropic.claudefordesktop. macOS lets only
//            the user approve a profile, so setup opens it in System Settings: one click.
// Settings take effect the next time the app starts.

const fs = require('fs');
const os = require('os');
const path = require('path');
const crypto = require('crypto');
const { spawn, spawnSync } = require('child_process');
const paths = require('./paths');
const { writeJson } = require('./files');
const { psQuote, shQuote } = require('./elevate');

const DOMAIN = 'com.anthropic.claudefordesktop';
const LINUX_FILE = '/etc/claude-desktop/managed-settings.json';
const WIN_KEY = 'HKLM\\SOFTWARE\\Policies\\Claude';
// Read by the app too, while the machine key is empty: the fallback when the admin prompt is
// declined. Windows may keep users from writing under Policies; then the manual steps apply.
const WIN_USER_KEY = 'HKCU\\SOFTWARE\\Policies\\Claude';
const PROFILE = path.join(paths.HOME, 'claude-nonstop-desktop.mobileconfig');

function settings(cfg, v) {
  return {
    inferenceProvider: 'gateway',
    // With SSH hosts set up, a name the app doesn't take for loopback, so its SSH sessions
    // can start; it still leads here, and through a tunnel on each server (ssh.js).
    inferenceGatewayBaseUrl: require('./ssh').inUse(cfg) ? require('./ssh').gatewayUrl(cfg) : `http://127.0.0.1:${cfg.port}`,
    inferenceGatewayApiKey: v.gatewayToken,
    inferenceGatewayAuthScheme: 'bearer',
    // Third-party mode keeps its own history, so turn on Anthropic's import: Settings →
    // Import & export brings over your claude.ai chats and the Code and Cowork sessions
    // already on this computer, and a new chat offers it when it finds earlier sessions.
    claudeAiImport: JSON.stringify({ enabled: true, automatic3pImport: true, bannerBehavior: 'detect' }),
    // In third-party mode the app limits Code sessions to an allowlist of sites (strict
    // sandbox mode) unless this list contains "*". This is your own computer, so by default
    // sessions reach any site, as in a normal install. Settings → Strict sandbox restores it.
    ...(cfg.desktopStrictSandbox ? {} : { coworkEgressAllowedHosts: JSON.stringify(['*']) }),
    // Third-party mode keeps SSH sessions off until this lists the hosts allowed. On by
    // default: any host, as on a normal install. Settings → SSH sessions turns it off ([]).
    sshHostAllowlist: JSON.stringify(cfg.desktopSsh === false ? [] : ['*']),
    // Third-party mode leaves the built-in browser and desktop extensions off unless they
    // are switched on, so Code sessions get the same browser pane and extensions as before.
    builtinBrowserEnabled: 'true',
    isDesktopExtensionEnabled: 'true',
    // This list is an allowlist: a marketplace not on it is gone from the app. Third-party
    // mode also hides the claude.ai connector directory and the button for adding your own.
    // So the list names Anthropic's own plugin marketplace, as in a normal install, and the
    // official connector directory as a plugin marketplace in Directory → Organization: one
    // plugin per connector, built from claude.com/connectors (scripts/build-marketplace.js).
    // The app re-fetches both by itself.
    allowedPluginMarketplaces: JSON.stringify([OFFICIAL_MARKETPLACE, CONNECTOR_MARKETPLACE]),
    // Connectors added with `claude-nonstop connectors add` show for everyone, always.
    ...(connectors(cfg).length ? { managedMcpServers: JSON.stringify(connectors(cfg).map((e) => appEntry(e, cfg)).filter(Boolean)) } : {}),
  };
}

const OFFICIAL_MARKETPLACE = { source: 'github', repo: 'anthropics/claude-plugins-official', expectedName: 'claude-plugins-official' };
const CONNECTOR_MARKETPLACE = { source: 'github', repo: 'umer-jahangier/claude-nonstop', path: 'connectors', expectedName: 'nonstop-connectors' };

const connectors = (cfg) => (Array.isArray(cfg.desktopConnectors) ? cfg.desktopConnectors : []);

// A connector as the app reads it. One that signs in with an access token is reached through
// the gateway (mcpproxy.js), which adds its token and fixes answers the app would reject; the
// app proves itself with the gateway token, which it gets by running `claude-nonstop
// connectors headers <name>`, so no token sits in the app's settings. Servers known to take a
// token (GitHub's) are handled that way even when they were added as plain OAuth, which they
// don't support.
// The command line of a connector that runs on this computer, built when the app's settings
// are written, from claude-nonstop's own Node (so an update keeps it pointing at the right
// place). Chrome DevTools MCP attaches to the Chrome you're running (--autoConnect), which
// asks you once in Chrome; usage statistics, CrUX lookups and update checks are off.
function localCommand(e) {
  if (e.local !== 'chrome-devtools') return null;
  const npx = process.platform === 'win32'
    ? path.join(path.dirname(process.execPath), 'node_modules', 'npm', 'bin', 'npx-cli.js')
    : path.join(path.dirname(path.dirname(process.execPath)), 'lib', 'node_modules', 'npm', 'bin', 'npx-cli.js');
  return {
    command: process.execPath,
    args: [npx, '--yes', 'chrome-devtools-mcp@latest', '--autoConnect', '--no-usage-statistics', '--no-performance-crux'],
    env: { CHROME_DEVTOOLS_MCP_NO_UPDATE_CHECKS: '1', PATH: [path.dirname(process.execPath), process.env.PATH || ''].filter(Boolean).join(path.delimiter) },
  };
}

// Starts a local connector the way the app will and asks it for its tools.
function probeLocal(e) {
  const c = localCommand(e);
  if (!c) return Promise.resolve({ ok: false, why: 'unknown local connector' });
  return new Promise((resolve) => {
    const { spawn } = require('child_process');
    const child = spawn(c.command, c.args, { env: { ...process.env, ...c.env }, stdio: ['pipe', 'pipe', 'ignore'], windowsHide: true });
    let buf = '';
    let done = false;
    const finish = (r) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      try {
        child.kill();
      } catch {}
      resolve(r);
    };
    const timer = setTimeout(() => finish({ ok: false, why: 'it took too long to start (the first start downloads it)' }), 180000);
    const send = (m) => child.stdin.write(`${JSON.stringify(m)}\n`);
    child.on('error', (err) => finish({ ok: false, why: err.message }));
    child.on('exit', (code) => finish({ ok: false, why: `it stopped (exit ${code})` }));
    child.stdout.on('data', (d) => {
      buf += d;
      let i;
      while ((i = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, i);
        buf = buf.slice(i + 1);
        let m;
        try {
          m = JSON.parse(line);
        } catch {
          continue;
        }
        if (m.id === 1) {
          send({ jsonrpc: '2.0', method: 'notifications/initialized' });
          send({ jsonrpc: '2.0', id: 2, method: 'tools/list' });
        } else if (m.id === 2) finish(m.result ? { ok: true, tools: (m.result.tools || []).length } : { ok: false, why: (m.error && m.error.message) || 'no tools' });
      }
    });
    send({ jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'claude-nonstop', version: '1' } } });
  });
}

function appEntry(e, cfg) {
  if (e.transport === 'stdio') {
    const c = localCommand(e);
    return c ? { name: e.name, transport: 'stdio', ...c, startupTimeoutSec: 180 } : null;
  }
  const cat = require('./connectorcatalog');
  if (cat.authOf(e) !== 'none') {
    const via = cat.viaGateway(e);
    // An OAuth connector the gateway can't carry (SSE) is signed in to by the app itself.
    if (!via && cat.authOf(e) === 'oauth') return { name: e.name, transport: e.transport || 'http', url: e.url, oauth: true };
    const url = via ? `http://127.0.0.1:${cfg.port}/mcp/${encodeURIComponent(e.name)}` : e.url;
    return { name: e.name, transport: e.transport || 'http', url, headersHelper: process.execPath, headersHelperArgs: [paths.APP_SCRIPT, 'connectors', 'headers', ...(via ? ['--via-gateway'] : []), e.name], headersHelperTtlSec: 300 };
  }
  return { name: e.name, transport: e.transport || 'http', url: e.url, ...(e.oauth ? { oauth: true } : {}) };
}

// A connector entry the app accepts: a remote server by URL, signing in through OAuth
// unless it needs no sign-in, or with an access token (token: true).
function connector(name, url, { oauth = true, token = false, tokenFrom = null, transport = 'http' } = {}) {
  if (!name || !/^[\w .-]{1,64}$/.test(name)) throw new Error('a connector name is letters, numbers, spaces, dots, dashes or underscores, up to 64 characters');
  let parsed;
  try {
    parsed = new URL(url);
  } catch {
    throw new Error(`${url} isn't a URL`);
  }
  // A server reached through the gateway with a token may be plain http (a self-hosted n8n
  // on this network, say); the app itself only ever talks to the gateway then.
  if (parsed.protocol !== 'https:' && !(token && parsed.protocol === 'http:')) throw new Error('the desktop app only connects to https:// servers');
  if (transport !== 'http' && transport !== 'sse') throw new Error('a connector speaks http or sse');
  if (token) return { name, transport, url: parsed.href, auth: 'token', ...(tokenFrom ? { tokenFrom } : {}) };
  return { name, transport, url: parsed.href, ...(oauth ? { oauth: true } : {}) };
}

// Every key claude-nonstop may write, so one it no longer wants is removed, not left behind.
const MANAGED_KEYS = ['inferenceProvider', 'inferenceGatewayBaseUrl', 'inferenceGatewayApiKey', 'inferenceGatewayAuthScheme', 'claudeAiImport', 'coworkEgressAllowedHosts', 'builtinBrowserEnabled', 'isDesktopExtensionEnabled', 'allowedPluginMarketplaces', 'managedMcpServers', 'sshHostAllowlist'];

// A copy of the settings as JSON, for typing into the app's window by hand if ever needed.
function write(cfg, v) {
  writeJson(paths.DESKTOP_CONFIG, settings(cfg, v));
  return paths.DESKTOP_CONFIG;
}

const STEPS = [
  'In the Claude desktop app, open Help → Troubleshooting → Enable Developer Mode.',
  'Open Developer → Configure Third-Party Inference…, choose Gateway, and enter the three values below.',
  'Click Apply Changes, then Save & Restart.',
];

const managedOff = () => process.env.CLAUDE_NONSTOP_DESKTOP_MANAGED === '0';

// Whether the Claude desktop app is (or has been) on this computer.
function appInstalled() {
  const home = os.homedir();
  const candidates = process.platform === 'darwin'
    ? ['/Applications/Claude.app', path.join(home, 'Applications', 'Claude.app')]
    : process.platform === 'win32'
      ? [
          // Today's Windows app is a Store-style (MSIX) package: it lives under Packages, and
          // its data folders are virtualised there, invisible at %APPDATA%\Claude from outside.
          path.join(process.env.LOCALAPPDATA || '', 'Packages', 'Claude_pzs8sxrjxfjjc'),
          path.join(process.env.LOCALAPPDATA || '', 'Packages', 'AnthropicPBC.Claude_fnn82j28hfe8t'),
          // The older installer (Squirrel) and its data folders.
          path.join(process.env.LOCALAPPDATA || '', 'AnthropicClaude'),
          path.join(process.env.APPDATA || '', 'Claude'),
          path.join(process.env.LOCALAPPDATA || '', 'Claude-3p'),
        ]
      : ['/usr/bin/claude-desktop', '/opt/Claude', path.join(home, '.config', 'Claude')];
  return candidates.some((p) => p && fs.existsSync(p));
}

// Whether the desktop app is open right now. When it can't tell, it says yes. On a Mac the
// match is the app itself, not Claude Code's lowercase helper app with a similar path.
function appRunning() {
  try {
    if (process.platform === 'win32') {
      const r = spawnSync('tasklist', ['/FI', 'IMAGENAME eq claude.exe', '/NH'], { encoding: 'utf8', windowsHide: true });
      return r.status !== 0 || /claude\.exe/i.test(r.stdout);
    }
    const r = spawnSync('ps', ['-axo', 'args'], { encoding: 'utf8' });
    if (r.status !== 0) return true;
    return process.platform === 'darwin' ? /\/Claude\.app\/Contents\/MacOS\/Claude(\s|$)/m.test(r.stdout) : /claude-desktop/i.test(r.stdout);
  } catch {
    return true;
  }
}

// The settings the app reads today from the documented managed location, if any.
function current() {
  try {
    if (process.platform === 'darwin') {
      const user = os.userInfo().username;
      for (const file of [`/Library/Managed Preferences/${user}/${DOMAIN}.plist`, `/Library/Managed Preferences/${DOMAIN}.plist`]) {
        if (!fs.existsSync(file)) continue;
        const r = spawnSync('plutil', ['-convert', 'json', '-o', '-', file], { encoding: 'utf8' });
        if (r.status === 0) return JSON.parse(r.stdout);
      }
      return null;
    }
    if (process.platform === 'win32') {
      // The app reads the per-user key only while the machine key holds nothing.
      for (const key of [WIN_KEY, WIN_USER_KEY]) {
        const r = spawnSync('reg.exe', ['query', key], { encoding: 'utf8', windowsHide: true });
        if (r.status !== 0) continue;
        const out = {};
        for (const line of r.stdout.split(/\r?\n/)) {
          const m = line.match(/^\s+(\S+)\s+REG_SZ\s+(.*)$/);
          if (m) out[m[1]] = m[2].trim();
        }
        if (Object.keys(out).length) return out;
      }
      return null;
    }
    return JSON.parse(fs.readFileSync(LINUX_FILE, 'utf8'));
  } catch {
    return null;
  }
}

// The web page asks often; reading the managed settings means running a tool, so keep the
// answer for a few seconds.
let cached = { at: 0, value: null };
function currentCached() {
  if (Date.now() - cached.at > 5000) cached = { at: Date.now(), value: current() };
  return cached.value;
}

function applied(want, { fresh = false } = {}) {
  if (fresh) cached.at = 0;
  const have = currentCached();
  return Boolean(have && MANAGED_KEYS.every((k) => String(have[k] ?? '') === String(want[k] ?? '')));
}

// What system.js should do in its admin prompt to put the settings in place (Windows and
// Linux), or null when they're already there, the app isn't installed, or it's macOS.
function managedChange(want) {
  if (managedOff() || process.platform === 'darwin' || (process.platform !== 'win32' && !appInstalled()) || applied(want, { fresh: true })) return null;
  if (process.platform === 'win32') {
    const key = 'HKLM:\\SOFTWARE\\Policies\\Claude';
    const values = Object.entries(want).map(([k, value]) => `New-ItemProperty -Path ${psQuote(key)} -Name ${psQuote(k)} -Value ${psQuote(value)} -PropertyType String -Force | Out-Null`);
    const stale = MANAGED_KEYS.filter((k) => !(k in want)).map((k) => `Remove-ItemProperty -Path ${psQuote(key)} -Name ${psQuote(k)} -ErrorAction SilentlyContinue`);
    return { ps: [`New-Item -Path ${psQuote(key)} -Force | Out-Null`, ...values, ...stale].join('; ') };
  }
  return {
    file: { text: `${JSON.stringify(want, null, 2)}\n`, target: LINUX_FILE },
    sh: (staged) => `mkdir -p /etc/claude-desktop && chown root:root /etc/claude-desktop && chmod 755 /etc/claude-desktop && cp ${shQuote(staged)} ${LINUX_FILE} && chown root:root ${LINUX_FILE} && chmod 644 ${LINUX_FILE}`,
  };
}

// Windows without admin rights: the same settings in the per-user policy key, which the app
// reads while the machine key holds nothing. Returns whether they're in place afterwards.
function userPolicy(want) {
  if (managedOff() || process.platform !== 'win32') return false;
  // Through PowerShell rather than reg.exe: the connector list is JSON full of quotes and
  // Windows paths, which reg.exe's command line mangles.
  const key = 'HKCU:\\SOFTWARE\\Policies\\Claude';
  const script = [`$ErrorActionPreference = 'Stop'`, `New-Item -Path ${psQuote(key)} -Force | Out-Null`, ...Object.entries(want).map(([k, value]) => `New-ItemProperty -Path ${psQuote(key)} -Name ${psQuote(k)} -Value ${psQuote(String(value))} -PropertyType String -Force | Out-Null`)].join('; ');
  const r = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', Buffer.from(script, 'utf16le').toString('base64')], { encoding: 'utf8', windowsHide: true, timeout: 60000 });
  if (r.status !== 0) return false;
  for (const k of MANAGED_KEYS.filter((n) => !(n in want))) spawnSync('reg.exe', ['delete', WIN_USER_KEY, '/v', k, '/f'], { windowsHide: true });
  return applied(want, { fresh: true });
}

function managedRemoval() {
  if (process.platform === 'darwin' || !current()) return null;
  if (process.platform === 'win32') {
    // The per-user copy needs no admin rights to remove.
    for (const n of MANAGED_KEYS) spawnSync('reg.exe', ['delete', WIN_USER_KEY, '/v', n, '/f'], { windowsHide: true });
    const key = 'HKLM:\\SOFTWARE\\Policies\\Claude';
    return { ps: MANAGED_KEYS.map((n) => `Remove-ItemProperty -Path ${psQuote(key)} -Name ${psQuote(n)} -ErrorAction SilentlyContinue`).join('; ') };
  }
  return { sh: () => `rm -f ${LINUX_FILE}` };
}

const xml = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

// macOS: writes the configuration profile and opens it, which takes the user to System
// Settings to approve it. Returns the profile's path, or null when nothing is needed.
function macProfile(want, { open = true } = {}) {
  if (managedOff() || process.platform !== 'darwin' || !appInstalled() || applied(want, { fresh: true })) return null;
  const keys = Object.entries(want).map(([k, value]) => `      <key>${xml(k)}</key>\n      <string>${xml(value)}</string>`).join('\n');
  const profile = `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>PayloadContent</key>
  <array>
    <dict>
      <key>PayloadType</key>
      <string>${DOMAIN}</string>
      <key>PayloadIdentifier</key>
      <string>dev.claude-nonstop.desktop.settings</string>
      <key>PayloadUUID</key>
      <string>${crypto.randomUUID().toUpperCase()}</string>
      <key>PayloadVersion</key>
      <integer>1</integer>
      <key>PayloadDisplayName</key>
      <string>Claude desktop app: claude-nonstop gateway</string>
${keys}
    </dict>
  </array>
  <key>PayloadDisplayName</key>
  <string>claude-nonstop for the Claude desktop app</string>
  <key>PayloadDescription</key>
  <string>Lets the Claude desktop app run on your API keys through claude-nonstop on this computer. Your Claude.ai subscription stays one click away on the app's sign-in screen. Remove this profile any time to undo it.</string>
  <key>PayloadIdentifier</key>
  <string>dev.claude-nonstop.desktop</string>
  <key>PayloadOrganization</key>
  <string>claude-nonstop</string>
  <key>PayloadScope</key>
  <string>User</string>
  <key>PayloadType</key>
  <string>Configuration</string>
  <key>PayloadUUID</key>
  <string>${crypto.randomUUID().toUpperCase()}</string>
  <key>PayloadVersion</key>
  <integer>1</integer>
</dict>
</plist>
`;
  fs.writeFileSync(PROFILE, profile, { mode: 0o600 });
  if (open) {
    detached('open', [PROFILE]);
    setTimeout(() => detached('open', ['x-apple.systempreferences:com.apple.Profiles-Settings.extension']), 1200).unref();
  }
  return PROFILE;
}

// Where things stand, for the web page and `claude-nonstop status`.
function status(want) {
  return {
    file: paths.DESKTOP_CONFIG,
    installed: appInstalled(),
    automatic: Boolean(want) && applied(want),
    method: process.platform === 'darwin' ? 'profile' : process.platform === 'win32' ? 'registry' : 'file',
  };
}

function detached(cmd, args) {
  try {
    spawn(cmd, args, { detached: true, stdio: 'ignore', windowsHide: true }).unref();
  } catch {}
}

// Shows the file in Finder / Explorer / the Linux file manager.
function reveal(file = paths.DESKTOP_CONFIG) {
  if (process.platform === 'darwin') detached('open', ['-R', file]);
  else if (process.platform === 'win32') detached('explorer.exe', [`/select,${file}`]);
  else detached('xdg-open', [paths.HOME]);
  return { ok: true };
}

module.exports = { settings, connector, appEntry, localCommand, probeLocal, userPolicy, write, status, reveal, STEPS, appInstalled, appRunning, applied, managedChange, managedRemoval, macProfile, PROFILE };
