'use strict';

// The local server: the gateway (/v1/*) and the web UI, on this computer only.
//   127.0.0.1:43117  always; the CLI and the desktop app use this address
//   [::1]:43117      too, since macOS resolves *.localhost names to IPv6 first
//   port 80          when the system allows it, so the web UI opens with no port number:
//                    http://claude.nonstop once setup has added it to the hosts file,
//                    http://claude-nonstop.localhost otherwise
//   port 443         HTTPS with the certificate setup made and this computer trusts
//                    (tls.js), so https://claude.nonstop shows no "Not secure" warning;
//                    plain-http visits to the short names are sent there
//   127.0.0.1:43118  HTTPS too, for the desktop app's SSH sessions: a reverse tunnel brings
//                    a server's own 127.0.0.1:43118 here, and https://claude.nonstop:43118
//                    names the gateway the same way on both machines (ssh.js)
// Every connection that doesn't come from this computer is closed before it's read.

const fs = require('fs');
const http = require('http');
const https = require('https');
const paths = require('./paths');
const config = require('./config');
const vault = require('./vault');
const state = require('./state');
const gateway = require('./gateway');
const keystore = require('./keystore');
const memory = require('./memory');
const events = require('./events');
const live = require('./live');
const { watchFile, signature } = require('./watch');
const hostsfile = require('./hostsfile');
const tls = require('./tls');
const { FRIENDLY_HOST, allowShortNames, hostAllowed, isShortName, isLoopback } = require('./hosts');
const { ensureHome, writeJson, readJson, log } = require('./files');
const pkg = require('../package.json');

// Settings and the vault are re-read whenever their files change (a time alone wouldn't do: two
// saves can fall into the same tick of the clock), so keys added from the
// CLI or another process are picked up without a restart.
function createContext() {
  const cache = { vaultAt: -1, cfgAt: -1, vault: null, cfg: null };
  const keyInUse = { desktop: null, sessions: null };
  let desktopNotedAt = 0;
  return {
    ports: null,
    current() {
      if (!cache.vault || signature(paths.VAULT) !== cache.vaultAt) {
        cache.vault = vault.loadWithTokens();
        cache.vaultAt = signature(paths.VAULT);
      }
      if (!cache.cfg || signature(paths.CONFIG) !== cache.cfgAt) {
        cache.cfg = config.load();
        cache.cfgAt = signature(paths.CONFIG);
      }
      return { cfg: cache.cfg, vault: cache.vault };
    },
    invalidate() {
      cache.vault = null;
      cache.cfg = null;
    },
    // The desktop app and terminal sessions are recorded apart, so the desktop app's key
    // never shows as the line your sessions are on.
    // The desktop app's requests went out on one of your subscription accounts.
    noteAccountInUse(account, { desktop = true } = {}) {
      state.setInUse(`account:${account.id}`);
      const who = desktop ? 'desktop' : 'sessions';
      const changed = keyInUse[who] !== `account:${account.id}`;
      if (desktop && (changed || Date.now() - desktopNotedAt > 60000)) {
        state.setDesktop(`${account.label} (subscription)`, 'account');
        desktopNotedAt = Date.now();
      }
      if (!changed) return;
      keyInUse[who] = `account:${account.id}`;
      log(`gateway: ${desktop ? 'the desktop app is' : 'sessions are'} using ${account.label} (subscription)`);
    },
    noteKeyInUse(entry, { desktop = false } = {}) {
      state.setInUse(`key:${entry.id}`);
      const who = desktop ? 'desktop' : 'sessions';
      const changed = keyInUse[who] !== entry.id;
      // The desktop app's "last used" also says it's on API keys right now (see
      // desktopadvice.js), so it's refreshed at most once a minute while requests come in.
      if (desktop && (changed || Date.now() - desktopNotedAt > 60000)) {
        state.setDesktop(entry.label);
        desktopNotedAt = Date.now();
      }
      if (!changed) return;
      keyInUse[who] = entry.id;
      if (!desktop) state.setCurrent(`API key: ${entry.label}`);
      log(`gateway: ${desktop ? 'the desktop app is' : 'sessions are'} using key "${entry.label}"`);
    },
  };
}

function createServer(ctx, tlsOptions = null) {
  live.start(ctx);
  const onRequest = (req, res) => {
    const fail = (err) => {
      log(`server error: ${err && err.stack ? err.stack : err}`);
      if (!res.headersSent) gateway.sendError(res, 500, 'api_error', `claude-nonstop: ${err.message}`);
      else res.destroy();
    };
    // Only answer under our own names: this blocks DNS-rebinding tricks from web pages.
    const secure = Boolean(req.socket.encrypted);
    req.secure = secure;
    req.allowedPorts = ctx.ports || new Set([server.address().port]);
    if (!hostAllowed(req.headers.host, req.allowedPorts, secure ? 443 : 80)) {
      gateway.sendError(res, 403, 'permission_error', 'claude-nonstop only answers on this computer');
      return;
    }
    const url = req.url || '/';
    if (!secure && ctx.tlsPort && isShortName(req.headers.host) && url !== '/health' && !url.startsWith('/v1/') && !url.startsWith('/mcp/') && !url.startsWith('/oauth/')) {
      const host = String(req.headers.host).toLowerCase().replace(/:\d+$/, '');
      res.writeHead(308, { location: `https://${host}${ctx.tlsPort === 443 ? '' : `:${ctx.tlsPort}`}${url}` });
      res.end();
      return;
    }
    if (url === '/health') {
      const body = JSON.stringify({ name: 'claude-nonstop', version: pkg.version, pid: process.pid });
      res.writeHead(200, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(body) });
      res.end(body);
      return;
    }
    if (url === '/hook' && req.method === 'POST') {
      // An event of a Claude Code session, for the notch. Its token opens nothing else.
      if (!gateway.sameToken(String(req.headers.authorization || '').replace(/^Bearer\s+/i, ''), ctx.current().vault.hookToken)) {
        gateway.sendError(res, 401, 'authentication_error', 'claude-nonstop: this is for the hooks claude-nonstop sets up itself.');
        return;
      }
      live.hook(req, res);
      return;
    }
    if (url.startsWith('/oauth/callback')) {
      // A connector's sign-in coming back from the service (mcpauth.js); the state checks it.
      require('./mcpauth').callback(new URL(url, 'http://x').searchParams).then((r) => {
        const esc = (t) => String(t).replace(/[<>&"]/g, (c) => ({ '<': '&lt;', '>': '&gt;', '&': '&amp;', '"': '&quot;' }[c]));
        const html = `<!doctype html><meta charset="utf-8"><title>${r.ok ? 'Connected' : 'Not connected'}</title><body style="font:16px/1.5 -apple-system,system-ui,sans-serif;max-width:34em;margin:4em auto;padding:0 1em"><h1 style="font-size:1.4em">${r.ok ? `${esc(r.name)} is connected` : "The sign-in didn't finish"}</h1><p>${r.ok ? 'You can close this tab: claude-nonstop takes it from here, and the connector works in Claude.' : esc(r.message || '')}</p></body>`;
        res.writeHead(r.ok ? 200 : 400, { 'content-type': 'text/html; charset=utf-8', 'content-length': Buffer.byteLength(html) });
        res.end(html);
      }).catch(fail);
      return;
    }
    const handler = url.startsWith('/v1/') ? gateway.handle : url.startsWith('/mcp/') ? require('./mcpproxy').handle : require('./ui').handle;
    Promise.resolve()
      .then(() => handler(req, res, ctx))
      .catch(fail);
  };
  const server = tlsOptions ? https.createServer(tlsOptions, onRequest) : http.createServer(onRequest);
  // For HTTPS too this fires on the raw connection, before any TLS handshake.
  server.on('connection', (socket) => {
    if (!isLoopback(socket.remoteAddress)) socket.destroy();
  });
  return server;
}

// Resolves with null once listening, or with the error if the address can't be used.
function listen(server, options) {
  return new Promise((resolve) => {
    const onError = (err) => {
      server.removeListener('listening', onListening);
      resolve(err);
    };
    const onListening = () => {
      server.removeListener('error', onError);
      resolve(null);
    };
    server.once('error', onError);
    server.once('listening', onListening);
    server.listen(options);
  });
}

// Port 80 lets the web UI open without a port number. Windows allows it outright; macOS
// allows it on the all-interfaces address (the loopback check keeps it private); Linux
// allows it once setup has given the private Node runtime that right, and otherwise the
// address carries the port instead.
async function listenLow(ctx, port, tlsOptions = null) {
  if (process.env.CLAUDE_NONSTOP_NO_PORT80 === '1') return null;
  const attempts = [{ port, host: '127.0.0.1' }];
  if (process.platform === 'darwin') attempts.push({ port, host: '::', ipv6Only: false });
  for (const options of attempts) {
    const server = createServer(ctx, tlsOptions);
    if (!(await listen(server, options))) return server;
  }
  return null;
}

// The addresses the gateway answers at, taken by itself or by the notch program (rest.js).
// Port 80 and 443 only where the system allows it. [{ host, port, secure }]
function addresses(cfg, secure) {
  const low = process.env.CLAUDE_NONSTOP_NO_PORT80 !== '1';
  return [
    { host: '127.0.0.1', port: cfg.port, secure: false },
    { host: '::1', port: cfg.port, secure: false },
    ...(low ? [{ host: '127.0.0.1', port: 80, secure: false }] : []),
    ...(secure && low ? [{ host: '127.0.0.1', port: 443, secure: true }] : []),
    ...(secure && cfg.sshTunnelPort ? [{ host: '127.0.0.1', port: cfg.sshTunnelPort, secure: true }] : []),
  ];
}

// `behind`: started by the notch program, which holds the addresses and passes connections on.
async function serve({ port, behind = false } = {}) {
  const rest = behind ? require('./rest') : null;
  const hello = behind ? rest.hello() : null;
  if (behind) keystore.unlocked(hello.key);
  ensureHome();
  const ctx = createContext();
  const mainPort = port || ctx.current().cfg.port;
  ctx.ports = new Set([mainPort]);
  let servers = [];
  const has = { 80: false, 443: false };
  let tlsOptions = null;

  // Takes the addresses itself. Throws when the main one is taken.
  const listenAll = async ({ first = true } = {}) => {
    const main = createServer(ctx);
    const failed = await listen(main, { port: mainPort, host: '127.0.0.1' });
    if (failed) throw failed;
    servers.push(main);

    const ipv6 = createServer(ctx);
    if (!(await listen(ipv6, { port: mainPort, host: '::1', ipv6Only: true }))) servers.push(ipv6);

    const port80 = await listenLow(ctx, 80);
    has[80] = Boolean(port80);
    if (port80) {
      servers.push(port80);
      ctx.ports.add(80);
    }
    if (first) prepareTls();
    const port443 = tlsOptions ? await listenLow(ctx, 443, tlsOptions) : null;
    has[443] = Boolean(port443);
    if (port443) {
      servers.push(port443);
      ctx.ports.add(443);
    }
    const tunnelPort = ctx.current().cfg.sshTunnelPort;
    if (tlsOptions && tunnelPort) {
      const tunnel = createServer(ctx, tlsOptions);
      const busy = await listen(tunnel, { port: tunnelPort, host: '127.0.0.1' });
      if (busy) log(`claude-nonstop: port ${tunnelPort} is in use, so SSH sessions in the desktop app can't reach the gateway (${busy.code || busy.message})`);
      else {
        servers.push(tunnel);
        ctx.ports.add(tunnelPort);
      }
    }
  };
  let renewed = false;
  const prepareTls = () => {
    renewed = tls.needsRenewal() && tls.renew();
    if (renewed) log('claude-nonstop: replaced the local HTTPS certificate with one Claude Code accepts (DNS names only)');
    tlsOptions = tls.serverOptions();
  };
  // Two ports of its own, picked by the system, which only the notch program is told.
  const listenBehind = async () => {
    const plain = createServer(ctx);
    const failed = await listen(plain, { port: 0, host: '127.0.0.1' });
    if (failed) throw failed;
    prepareTls();
    const secure = tlsOptions ? createServer(ctx, tlsOptions) : null;
    if (secure) await listen(secure, { port: 0, host: '127.0.0.1' });
    servers.push(plain, ...(secure ? [secure] : []));
    for (const [p] of hello.ports || []) {
      ctx.ports.add(p);
      if (p in has) has[p] = true;
    }
    for (const server of servers) rest.watch(server);
    rest.tell(`ready ${plain.address().port} ${secure ? secure.address().port : 0}`);
  };
  const remembered = memory.load();
  if (behind) await listenBehind();
  else await listenAll();

  const startedAt = new Date().toISOString();
  let uiUrl = '';
  // Where the notch finds this gateway. Readable by this user only.
  const forNotch = () => writeJson(paths.NOTCH, { port: mainPort, token: ctx.current().vault.notchToken, pid: process.pid });
  forNotch();
  const publish = () => {
    const short = hostsfile.mapped();
    allowShortNames(short);
    ctx.tlsPort = short && has[443] ? 443 : null;
    const next = ctx.tlsPort
      ? `https://${hostsfile.PRIMARY}`
      : `http://${short ? hostsfile.PRIMARY : FRIENDLY_HOST}${has[80] ? '' : `:${mainPort}`}`;
    try {
      const wired = require('./clients').apply();
      if (!wired.ok) log(`claude-nonstop: couldn't point Claude Code at the gateway (${wired.reason})`);
    } catch (err) {
      log(`claude-nonstop: couldn't point Claude Code at the gateway (${err.message})`);
    }
    if (next === uiUrl) return;
    uiUrl = next;
    writeJson(paths.SERVER, { pid: process.pid, port: mainPort, uiUrl, version: pkg.version, startedAt });
    log(`claude-nonstop ${pkg.version}: gateway on http://127.0.0.1:${mainPort}, web UI at ${uiUrl}`);
  };
  // Whoever woke it up is answered first.
  if (behind) await new Promise((resolve) => setTimeout(resolve, 60));
  publish();
  // Reverse tunnels for the desktop app's SSH sessions, kept up while the server runs and
  // matched to the settings whenever they change.
  const ssh = require('./ssh');
  const native = require('./native');
  const due = require('./due');
  if (renewed) {
    for (const host of ctx.current().cfg.sshHosts || []) {
      const r = ssh.prepare(host);
      if (!r.ok) log(`claude-nonstop: couldn't give ${host} the new certificate (${r.why}); run \`claude-nonstop ssh add ${host}\` again`);
    }
  }
  ssh.reconcile(ctx.current().cfg);
  // Behind the notch program until that is gone or lets go (below).
  let standsAlone = !behind;
  // Files other processes change (the CLI, setup) are watched, never looked at on a timer.
  const watched = [
    watchFile(paths.CONFIG, () => {
      ssh.reconcile(config.load());
      // Switched on in the settings: the notch starts. Switched off, it ends by itself.
      if (standsAlone) native.follow(config.load());
      due.plan();
      arrange();
      live.changed();
    }),
    // Setup may add the short names while the server runs; pick them up when it does.
    watchFile(hostsfile.hostsPath(), publish),
    // Tokens change with a reset.
    watchFile(paths.VAULT, () => {
      ctx.invalidate();
      forNotch();
    }),
  ];

  // Sessions are started by the CLI in other processes; they record the line they chose in
  // state.json, which is watched here so the web UI hears about every new session live.
  let lastCurrent = state.load().current;
  let lastInUse = (state.load().inUse || {}).line;
  watched.push(watchFile(paths.STATE, () => {
    const s = state.load();
    const now = s.current;
    if (now && now !== lastCurrent) events.emit('current', { label: now });
    lastCurrent = now;
    // The line requests go out on moved: the page moves its cable there.
    const inUse = (s.inUse || {}).line;
    if (inUse && inUse !== lastInUse) events.emit('in-use', { line: inUse });
    lastInUse = inUse;
    live.changed();
  }));
  // A watch can miss a change (on a network drive, say): look once when a page or the notch opens.
  ctx.lookAgain = () => watched.forEach((w) => w.look());

  // The notch and the widget start with the gateway, so there's one thing that starts at login.
  // After an update, or where they couldn't be fetched yet, theirs is fetched a little later.
  if (process.env.CLAUDE_NONSTOP_NO_NATIVE !== '1') {
    if (!behind) native.follow(ctx.current().cfg);
    // The notch program can't be replaced while it passes connections on. It does that itself,
    // once this gateway sleeps.
    native.replaceLater(behind);
    setTimeout(() => native.ensure(), Number(process.env.CLAUDE_NONSTOP_NATIVE_DELAY_MS || 12000)).unref();
  }

  if (process.env.CLAUDE_NONSTOP_NO_STARTUP_CHECK !== '1') {
    // One that woke up knows all this from before. It asks again when something is due, or when
    // somebody uses it.
    const now = !(behind && remembered);
    // Find out where every account and key stands. The gateway starts at login, so give the
    // network a few seconds to come up first.
    if (now) setTimeout(() => require('./checks').all(), 5000).unref();
    // Says when to switch the desktop app between your Claude.ai account and API keys.
    setTimeout(() => require('./desktopadvice').start(), now ? 6000 : 500).unref();
    // How much of each account's plan is used.
    setTimeout(() => require('./usage').start({ now }), now ? 7000 : 500).unref();
    // Each provider's model list, read from its API with your own keys and sign-ins.
    setTimeout(() => require('./models').start({ now }), now ? 20000 : 500).unref();
  }
  // Claude.ai sign-ins last a few hours. Any about to run out is renewed, so accounts stay usable
  // on a computer where nothing else runs Claude Code. New versions are looked for as well.
  setTimeout(() => require('./update').whenUpdated(() => {
    log('restarting on the new version');
    memory.save();
    const info = readJson(paths.SERVER, null);
    if (info && info.pid === process.pid) fs.rmSync(paths.SERVER, { force: true });
    for (const server of servers) server.close();
    // Under launchd, systemd or the notch program, this code makes them start the new version.
    if (behind || process.env.CLAUDE_NONSTOP_SUPERVISED === '1') process.exit(75);
    // Otherwise (the Windows startup entry, desktop autostart) start it ourselves.
    setTimeout(() => {
      require('./service').startDetached();
      process.exit(0);
    }, 500);
  }), behind ? 150 : 0);
  if (process.env.CLAUDE_NONSTOP_NO_STARTUP_CHECK !== '1') setTimeout(() => due.start(), behind ? 200 : 8000).unref();

  const stop = (code = 0) => {
    memory.save();
    const info = readJson(paths.SERVER, null);
    if (info && info.pid === process.pid) fs.rmSync(paths.SERVER, { force: true });
    for (const w of watched) w.close();
    for (const server of servers) server.close();
    require('./ssh').stopAll();
    process.exit(code);
  };
  process.on('SIGTERM', () => stop(0));
  process.on('SIGINT', () => stop(0));

  // Behind the notch program: sleep when nobody needs it, and take over when the program is gone.
  if (behind) {
    const takeOver = async (why) => {
      if (standsAlone) return;
      standsAlone = true;
      rest.stop();
      log(`rest: ${why}; answering directly from now on`);
      for (let i = 0; ; i++) {
        try {
          await listenAll({ first: false });
          break;
        } catch (err) {
          // The notch program lets go of its addresses a moment after it says so.
          if (i >= 50) return log(`rest: couldn't take port ${mainPort} back (${err.code || err.message})`);
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
      }
      publish();
      forNotch();
      native.replaceLater(false);
      native.follow(config.load());
    };
    rest.listen({
      rest: () => {
        rest.writeWake();
        stop(0);
      },
      stay: () => rest.used(),
      yours: () => takeOver('the setting is off'),
      end: () => takeOver('the notch program ended'),
    });
    rest.start({ why: hello.why, whenQuiet: () => rest.tell('rest?') });
  }

  // The setting was switched on or off while this gateway runs.
  let handing = false;
  const arrange = async () => {
    const want = Boolean(config.load().sleeps);
    if (!standsAlone) {
      if (!want) {
        native.forgetDoor();
        rest.tell('let go');
      }
      return;
    }
    if (!want || handing || !native.program('notch')) return;
    handing = true;
    // The notch program can take the addresses only once they're free. Until it answers, this
    // gateway is ready to take them back.
    native.writeDoor(addresses(ctx.current().cfg, Boolean(tlsOptions)));
    const before = servers;
    servers = [];
    for (const server of before) server.close();
    native.open('notch', ['--replace']);
    if (await answeredByAnother(mainPort)) {
      log('rest: the notch program holds the addresses now; this gateway ends once its last connection does');
      memory.save();
      events.bus.removeAllListeners('event');
      for (const w of watched) w.close();
      for (const server of before) if (server.closeIdleConnections) server.closeIdleConnections();
      const end = () => process.exit(0);
      setTimeout(end, 10 * 60000).unref();
      require('./ui').endStreams();
      Promise.all(before.map((server) => new Promise((resolve) => server.getConnections((_, n) => (n ? server.once('close', resolve) : resolve()))))).then(end);
      return;
    }
    log("rest: the notch program didn't take the addresses, so the gateway stays awake");
    native.forgetDoor();
    native.open('notch', ['--replace']);
    config.update((c) => (c.sleeps = false));
    await listenAll({ first: false }).catch((err) => log(`rest: couldn't take port ${mainPort} back (${err.code || err.message})`));
    handing = false;
  };
  // It may have been switched off while this gateway started, before its settings were watched.
  if (behind && !config.load().sleeps) arrange();
}

// Whether somebody else's gateway answers at this port within 12 seconds.
async function answeredByAnother(port) {
  for (let i = 0; i < 60; i++) {
    const r = await require('./http').request(`http://127.0.0.1:${port}/health`, { timeoutMs: 10000 });
    try {
      if (r.status === 200 && JSON.parse(r.body).pid !== process.pid) return true;
    } catch {}
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  return false;
}

module.exports = { addresses, answeredByAnother, serve, createServer, createContext };
