'use strict';

// Requests from the gateway to the services, over kept-alive connections. What this adds to
// plain http(s).request is noticing a connection that is no use any more:
//   - one that can't be opened within about 10 seconds
//   - one kept from before the computer slept or changed networks: dropped, not reused
//   - one whose network is gone partway through a request (Wi-Fi off, cable out)
//   - a service that took the request and says nothing for minutes
// Each is a connection error (link.js), so the request can wait and be sent again.

const http = require('http');
const https = require('https');
const link = require('./link');

// A kept connection is used again only this soon after its last request. By the clock, so
// time the computer spent asleep counts.
const REUSE_MS = 30000;
// How long a streaming request may go without an answer: what Claude Code itself allows on a
// direct connection, plus a second for every 32 KB sent.
const firstByteMs = (length) => (Number(process.env.CLAUDE_NONSTOP_FIRST_BYTE_MS) || 180000) + Math.floor(length / 32768) * 1000;
const FREED = Symbol('freed at');

const agents = {
  'http:': new http.Agent({ keepAlive: true }),
  'https:': new https.Agent({ keepAlive: true }),
};
for (const agent of Object.values(agents)) agent.on('free', (socket) => (socket[FREED] = Date.now()));

// Closes idle connections: all of them, or only those last used too long ago.
function dropIdle({ olderThanMs = 0 } = {}) {
  for (const agent of Object.values(agents)) {
    for (const socket of Object.values(agent.freeSockets).flat()) {
      if (Date.now() - (socket[FREED] || 0) >= olderThanMs) socket.destroy();
    }
  }
}

const failed = (code, message) => Object.assign(new Error(message), { code });

// Requests under way, looked at every few seconds while there are any: when the address a
// connection was made from is gone, no answer can come over it, and no error would for minutes.
const underWay = new Set();
let watch = null;
function track(entry) {
  underWay.add(entry);
  if (!watch) {
    watch = setInterval(() => {
      const own = new Set(link.ownAddresses().map((a) => a.address));
      for (const { socket, upstream } of [...underWay]) {
        const from = String(socket.localAddress || '').replace(/^::ffff:/, '').replace(/%.*$/, '');
        if (from && !own.has(from)) upstream.destroy(failed('ENETDOWN', 'the network this request went out on is gone'));
      }
    }, 5000);
    watch.unref();
  }
  return () => {
    underWay.delete(entry);
    if (!underWay.size && watch) {
      clearInterval(watch);
      watch = null;
    }
  };
}

function once(target, method, body, headers, { stream, signal }) {
  return new Promise((resolve) => {
    let connecting = null;
    let answering = null;
    let untrack = () => {};
    const cancel = () => upstream.destroy(failed('ABORTED', 'the client left before the answer'));
    const finish = (value) => {
      clearTimeout(connecting);
      clearTimeout(answering);
      if (signal) signal.removeEventListener('abort', cancel);
      resolve(value);
    };
    const upstream = (target.protocol === 'https:' ? https : http).request(target, { method, headers, agent: agents[target.protocol] }, (res) => {
      link.reached(target.origin);
      finish({ res, upstream });
    });
    upstream.on('socket', (socket) => {
      untrack = track({ socket, upstream });
      const sent = () => {
        clearTimeout(connecting);
        if (stream) answering = setTimeout(() => upstream.destroy(failed('ETIMEDOUT', 'the service took the request and never answered')), firstByteMs(body.length));
      };
      if (!socket.connecting) {
        sent();
        return;
      }
      // A connection that dies without a word (no packet says so) is noticed in about 20 s.
      socket.setKeepAlive(true, 10000);
      const ms = link.connectMs();
      connecting = setTimeout(() => upstream.destroy(failed('ETIMEDOUT', `no connection within ${Math.round(ms / 1000)}s`)), ms);
      socket.once(socket.encrypted ? 'secureConnect' : 'connect', sent);
    });
    upstream.on('error', (error) => finish({ error, reused: upstream.reusedSocket }));
    upstream.on('close', () => untrack());
    // Nobody waits for the answer any more: it isn't worth anybody's usage.
    if (signal) signal.addEventListener('abort', cancel, { once: true });
    upstream.end(body.length ? body : undefined);
  });
}

// Sends one request. Resolves { res, upstream } when an answer starts, or { error }. `signal`
// cancels it while there's no answer yet; after that, whoever reads the answer does.
async function forward(url, method, body, headers, { stream = false, signal = null } = {}) {
  let target;
  try {
    target = new URL(url);
  } catch (error) {
    return { error };
  }
  if (!agents[target.protocol]) return { error: new Error(`Unsupported protocol: ${target.protocol}`) };
  dropIdle({ olderThanMs: REUSE_MS });
  if (signal && signal.aborted) return { error: failed('ABORTED', 'the client left') };
  let r = await once(target, method, body, headers, { stream, signal });
  if (r.error && r.error.code !== 'ABORTED') {
    // The other kept connections are likely just as dead.
    dropIdle();
    // A kept connection the service had closed meanwhile: not a problem, just a new one needed.
    if (r.reused && ['ECONNRESET', 'EPIPE', 'ECONNABORTED'].includes(r.error.code)) r = await once(target, method, body, headers, { stream, signal });
  }
  return r;
}

module.exports = { forward, dropIdle, underWay: () => underWay.size };
