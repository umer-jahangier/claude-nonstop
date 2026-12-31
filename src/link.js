'use strict';

// What this computer can reach right now, and waiting for it to come back.
//
// Nothing here runs by itself. A connection is checked only while a request waits for one
// (hold), or when something asks (check). However many requests wait, they share one check:
// quickly at first, then every 5 seconds, until the last one is sent or gives up.
//
// It also tells apart "there is no internet" and "one service can't be reached", and says
// each change once: when the connection is lost, and when it's back.

const net = require('net');
const os = require('os');
const tls = require('tls');
const events = require('./events');
const { log } = require('./files');

// How long one connection attempt may take, and one while requests wait (shorter, so a
// connection that comes back during a check that is getting nowhere is noticed soon).
const connectMs = () => Number(process.env.CLAUDE_NONSTOP_CONNECT_MS) || 10000;
const checkMs = () => Math.min(connectMs(), 5000);
// The waits between checks while something waits. The last one repeats.
const DELAYS = [250, 500, 1000, 2000, 3000, 5000];
const delays = () => {
  const given = (process.env.CLAUDE_NONSTOP_RECONNECT_MS || '').split(',').map(Number).filter((n) => n > 0);
  return given.length ? given : DELAYS;
};
// Services asked, all at once, to tell "no internet" from "this one service is down". They are
// the ones claude-nonstop talks to anyway, and only a connection is made: nothing is sent.
const INTERNET = ['https://api.anthropic.com', 'https://api.openai.com', 'https://generativelanguage.googleapis.com'];
const internetOrigins = () => (process.env.CLAUDE_NONSTOP_INTERNET_CHECK ? process.env.CLAUDE_NONSTOP_INTERNET_CHECK.split(',').filter(Boolean) : INTERNET);

const CODES = new Set(['ENOTFOUND', 'EAI_AGAIN', 'EAI_FAIL', 'ECONNREFUSED', 'ECONNRESET', 'ECONNABORTED', 'ETIMEDOUT', 'ESOCKETTIMEDOUT', 'EHOSTUNREACH', 'EHOSTDOWN', 'ENETUNREACH', 'ENETDOWN', 'ENETRESET', 'EADDRNOTAVAIL', 'EPIPE', 'EPROTO', 'ERR_STREAM_PREMATURE_CLOSE', 'UND_ERR_CONNECT_TIMEOUT', 'UND_ERR_SOCKET']);
const CERTIFICATE = /CERT|SELF_SIGNED|UNABLE_TO_(VERIFY|GET)|ALTNAME/i;
// What Claude Code, Node and our own helpers say when a connection failed.
const WORDS = /unable to connect|can't reach the api|no internet route|connection (refused|dropped|lost|closed|reset|error|timed out)|couldn't connect through your proxy|socket hang up|socket is closed|fetch failed|network (error|socket)|no response from api|no answer within|no connection within|request timed out|timed out after|your computer went to sleep|FailedToOpenSocket|ConnectionRefused|dial tcp|no such host|i\/o timeout|network is unreachable|getaddrinfo/i;

const isCertificateError = (err) => Boolean(err && CERTIFICATE.test(String(err.code || '')));
function isConnectionError(err) {
  if (!err) return false;
  if (err.offline || CODES.has(err.code) || isCertificateError(err)) return true;
  return isConnectionText(err.message);
}
const isConnectionText = (text) => {
  const t = String(text || '');
  return WORDS.test(t) || [...CODES].some((c) => t.includes(c));
};

// An error for a request that never reached the service: callers can tell it from a refusal.
function unreachable(url, detail) {
  let origin = null;
  try {
    origin = new URL(url).origin;
  } catch {}
  const err = new Error(`couldn't reach ${origin || url}: ${detail || 'no answer'}`);
  err.offline = true;
  err.origin = origin;
  return err;
}

// ---------------------------------------------------------------- one connection

// Opens a connection (with its TLS handshake for https) and closes it again. Resolves null
// when that worked, or the error.
function connect(origin, timeoutMs) {
  return new Promise((resolve) => {
    let url;
    try {
      url = new URL(origin);
    } catch (err) {
      resolve(err);
      return;
    }
    const secure = url.protocol === 'https:';
    const host = url.hostname.replace(/^\[|\]$/g, '');
    const port = Number(url.port) || (secure ? 443 : 80);
    let socket;
    const done = (err) => {
      clearTimeout(timer);
      if (socket) {
        socket.removeAllListeners();
        socket.on('error', () => {});
        socket.destroy();
      }
      resolve(err);
    };
    const timer = setTimeout(() => done(Object.assign(new Error(`no connection within ${Math.round(timeoutMs / 1000)}s`), { code: 'ETIMEDOUT' })), timeoutMs);
    try {
      socket = secure ? tls.connect({ host, port, ...(net.isIP(host) ? {} : { servername: host }) }, () => done(null)) : net.connect({ host, port }, () => done(null));
      socket.on('error', (err) => done(err));
    } catch (err) {
      done(err);
    }
  });
}

// Whether a service can be reached right now. Asked for by several at once, it's checked once.
const checking = new Map(); // origin -> promise
function check(origin, { timeoutMs = checkMs() } = {}) {
  if (checking.has(origin)) return checking.get(origin);
  const asked = connect(origin, timeoutMs)
    .then((err) => ({ ok: !err, error: err }))
    .finally(() => checking.delete(origin));
  checking.set(origin, asked);
  return asked;
}

// This computer's own addresses, loopback included. Empty of anything else: no network at all.
const ownAddresses = () => Object.values(os.networkInterfaces()).flat().filter(Boolean);
const hasNetwork = () => ownAddresses().some((a) => !a.internal);

// Whether anything besides `except` answers, so the internet itself works. Requests that fail
// together ask this one after the other: the answer holds for a moment.
const SAME_MS = 500;
let answered = { for: '', at: 0, works: null };
function internetWorks(except = []) {
  const others = internetOrigins().filter((o) => !except.includes(o));
  if (!hasNetwork() || !others.length) return Promise.resolve(false);
  const about = others.join(' ');
  if (answered.for !== about || Date.now() - answered.at > SAME_MS) answered = { for: about, at: Date.now(), works: anyAnswers(others) };
  return answered.works;
}
function anyAnswers(others) {
  return new Promise((resolve) => {
    let left = others.length;
    for (const origin of others) {
      check(origin).then(({ ok }) => {
        if (ok) resolve(true);
        else if (--left === 0) resolve(false);
      });
    }
  });
}

// ---------------------------------------------------------------- lost and back

let down = null; // { kind: 'internet' | 'service', service, origins, since }

// Says what can't be reached: the internet, or only this service. `service` is its name.
async function lost(origins, service, error = null) {
  const works = await internetWorks(origins);
  const next = { kind: works ? 'service' : 'internet', service: works ? service : null, certificate: isCertificateError(error), origins: [...origins] };
  if (!down) {
    down = { ...next, since: Date.now() };
    log(`link: ${works ? `${service} can't be reached, though the internet works` : 'no internet connection'}`);
    events.emit('connection', { state: 'lost', kind: down.kind, service: down.service });
  } else if (down.kind !== next.kind || down.service !== next.service) {
    down = { ...next, since: down.since };
    events.notify('connection', { state: 'lost', kind: down.kind, service: down.service });
  }
  return next;
}

// Something answered: if that ends an outage, say so once.
function reached(origin) {
  if (!down || (down.kind === 'service' && !down.origins.includes(origin))) return;
  const was = down;
  down = null;
  log(`link: ${was.kind === 'internet' ? 'the internet connection is back' : `${was.service} can be reached again`} after ${Math.round((Date.now() - was.since) / 1000)}s`);
  events.emit('connection', { state: 'back', kind: was.kind, service: was.service });
}

// What to show: { ok } or { ok: false, kind, service, since, waiting }.
const status = () => (down ? { ok: false, kind: down.kind, service: down.service, since: down.since, waiting: waiters.size } : { ok: true });

// One look, for when somebody opens a page or the network just changed. Does nothing while
// the connection is fine.
async function look() {
  if (waiters.size) poke();
  if (!down) return status();
  const origins = down.kind === 'internet' ? internetOrigins() : down.origins;
  const results = await Promise.all(origins.map(async (o) => ({ o, ok: (await check(o)).ok })));
  const good = results.find((r) => r.ok);
  if (good) reached(good.o);
  return status();
}

// ---------------------------------------------------------------- waiting

const waiters = new Set();
let timer = null;
let attempt = 0;
let startedAt = 0;
let endedAt = 0;
let looking = false;

function schedule() {
  if (timer || looking || !waiters.size) return;
  const list = delays();
  // A session may wait for hours (a laptop with no Wi-Fi): after 10 minutes, every 30 seconds.
  const next = Date.now() - startedAt > 10 * 60000 ? Math.max(30000, list[list.length - 1]) : list[Math.min(attempt++, list.length - 1)];
  timer = setTimeout(round, next);
}

async function round() {
  timer = null;
  looking = true;
  const wanted = new Set([...waiters].flatMap((w) => w.origins));
  await Promise.all([...wanted].map(async (origin) => {
    const { ok } = await check(origin);
    if (!ok) return;
    const now = Date.now();
    for (const w of [...waiters]) if (w.origins.includes(origin) && now >= w.notBefore) w.finish('back');
  }));
  looking = false;
  schedule();
}

// Checks again now instead of at the next turn.
function poke() {
  attempt = 0;
  if (!timer) return;
  clearTimeout(timer);
  timer = null;
  round();
}

// Waits until one of these services can be reached. Resolves 'back', 'timeout' after `ms`, or
// 'gone' when `signal` aborts (whoever waited has left). `again` is how many times in a row
// this one was sent and failed straight away: it then waits longer before the next try.
function hold({ origins, ms, signal = null, again = 0 }) {
  return new Promise((resolve) => {
    if (signal && signal.aborted) {
      resolve('gone');
      return;
    }
    const list = delays();
    if (!waiters.size) {
      startedAt = Date.now();
      if (Date.now() - endedAt > 60000) attempt = 0;
    }
    const waiter = { origins: [...origins], notBefore: again ? Date.now() + list[Math.min(again, list.length) - 1] : 0 };
    const limit = Number.isFinite(ms) ? setTimeout(() => waiter.finish('timeout'), Math.max(0, ms)) : null;
    const leave = () => waiter.finish('gone');
    waiter.finish = (how) => {
      if (!waiters.delete(waiter)) return;
      clearTimeout(limit);
      if (signal) signal.removeEventListener('abort', leave);
      if (!waiters.size) {
        // Nobody waits any more, so nothing checks any more.
        clearTimeout(timer);
        timer = null;
        endedAt = Date.now();
      }
      resolve(how);
    };
    waiters.add(waiter);
    if (signal) signal.addEventListener('abort', leave, { once: true });
    schedule();
  });
}

module.exports = { connectMs, isConnectionError, isConnectionText, isCertificateError, unreachable, check, internetWorks, hasNetwork, ownAddresses, lost, reached, status, look, hold, poke, waiting: () => waiters.size };
