'use strict';

// What the gateway does without being asked, and when: renewing a sign-in that's about to run
// out, reading an account's numbers when its limit ends, and looking for a new version. There is
// one timer, set for the next of them, and nothing in between. A gateway that sleeps writes that
// moment to wake.json, and the notch program wakes it then (rest.js).

const config = require('./config');
const state = require('./state');
const usage = require('./usage');
const events = require('./events');
const link = require('./link');
const { log } = require('./files');

const MIN = 60000;
const DAY = 24 * 60 * MIN;
const EARLY = 10 * MIN; // a sign-in is renewed this long before it runs out

let tries = {}; // account id -> { n, at, refused } renewals that didn't work
let back = {}; // account id -> when its numbers were last read because a limit had ended
let updateAt = 0; // the last look for a new version
let postponed = null; // { n, until } nothing could be reached

let timer = null;
let running = false;
let started = 0;

// When this account's sign-in has to be renewed, so that no request ever waits for it and no
// account needs signing in again. It's done through Claude Code's one-word usage check, which
// renews before it asks. Paused accounts and those at their limit are kept alive too. Nothing is
// spent on a sign-in with time left: about one tiny request per account and sign-in lifetime.
// ChatGPT and Google sign-ins renew themselves when they're used.
//
// One that was refused isn't tried again until
// somebody signed in; one that failed otherwise is, after 5 minutes, then 10, 20, up to 6 hours.
function renewAt(account) {
  const creds = usage.readCredentials(account);
  if (!creds || !creds.expiresAt) return null;
  const due = creds.expiresAt - EARLY;
  const t = tries[account.id];
  if (!t || usage.credentialsChangedAt(account) > t.at) return due;
  return t.refused ? null : Math.max(due, t.at + Math.min(5 * 2 ** (t.n - 1), 360) * MIN);
}

async function renew(account) {
  log(`gateway: ${account.label}: sign-in token expires soon, renewing it`);
  const r = await require('./checks').account(account);
  const creds = usage.readCredentials(account);
  if (creds && creds.expiresAt - EARLY > Date.now()) delete tries[account.id];
  else tries[account.id] = { n: Math.min(((tries[account.id] || {}).n || 0) + 1, 10), at: Date.now(), refused: Boolean(r && !r.ok && r.kind === 'signed-out') };
}

// When a limit of this account ends that hasn't been looked at since.
function backAt(account, s) {
  const u = s.usage[account.id] || {};
  const r = s.accounts[account.id];
  const ends = [r && !r.ok ? r.until : null, ...[u.session, u.week].map((w) => (w && w.pct >= 100 ? w.resetsAt : null))];
  const open = ends.filter((t) => t && t + MIN / 2 > (back[account.id] || 0));
  return open.length ? Math.min(...open) + MIN / 2 : null;
}

// Everything that's coming up: [{ at, why, run }].
function jobs() {
  const cfg = config.load();
  const s = state.load();
  const out = [];
  for (const account of cfg.accounts) {
    if ((account.provider || 'anthropic') !== 'anthropic') continue;
    const at = renewAt(account);
    if (at !== null) out.push({ at, why: 'sign-in', run: () => renew(account) });
    const ends = account.enabled === false ? null : backAt(account, s);
    if (ends !== null) out.push({ at: ends, why: 'limit over', run: () => { back[account.id] = Date.now(); return usage.refresh(account); } });
  }
  if (started && cfg.autoUpdate !== false) out.push({ at: Math.max(updateAt + DAY, started + Number(process.env.CLAUDE_NONSTOP_UPDATE_DELAY_MS || MIN)), why: 'update', run: () => { updateAt = Date.now(); return require('./update').look(); } });
  return out;
}

// The next moment something is due, for the timer or for wake.json. Null when there's nothing.
function next() {
  const first = jobs().sort((a, b) => a.at - b.at)[0];
  if (!first) return null;
  return { at: Math.max(first.at, postponed ? postponed.until : 0), why: first.why };
}

function plan() {
  clearTimeout(timer);
  timer = null;
  if (!started || running) return;
  const n = next();
  if (n) timer = setTimeout(run, Math.min(Math.max(n.at - Date.now(), 1000), 2 ** 31 - 1)).unref();
}

// Does everything that's due now, one after the other.
async function run() {
  if (running) return;
  const now = jobs().filter((j) => j.at <= Date.now() + 1000);
  if (!now.length) return plan();
  running = true;
  try {
    // A computer that just woke up needs a moment for its network.
    const origin = new URL(config.load().upstream).origin;
    if (!(await link.check(origin)).ok && (await link.hold({ origins: [origin], ms: 2 * MIN })) !== 'back') {
      postponed = { n: postponed ? postponed.n + 1 : 1, until: 0 };
      postponed.until = Date.now() + Math.min(10 * 2 ** (postponed.n - 1), 120) * MIN;
      return;
    }
    postponed = null;
    for (const j of now) await Promise.resolve().then(j.run).catch((err) => log(`due: ${j.why}: ${err.message}`));
  } finally {
    running = false;
    plan();
  }
}

// Runs in the gateway. What's due changes with the settings, with every check, and when the
// connection is back.
function start() {
  if (started) return;
  started = Date.now();
  let soon = null;
  const again = () => {
    if (!soon) soon = setTimeout(() => ((soon = null), plan()), 2000).unref();
  };
  events.bus.on('event', (e) => {
    if ((e.type === 'checks' && !e.checking) || e.type === 'usage') again();
    if (e.type === 'connection' && e.state === 'back') {
      postponed = null;
      again();
    }
  });
  start.again = again;
  run();
}

module.exports = {
  start,
  plan: () => start.again && start.again(),
  next,
  run,
  busy: () => running,
  remember: () => ({ tries, back, updateAt }),
  recall: (m) => {
    tries = m.tries || {};
    back = m.back || {};
    updateAt = Number(m.updateAt) || 0;
  },
};
