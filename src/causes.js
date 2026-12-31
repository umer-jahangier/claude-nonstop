'use strict';

// Why a line couldn't answer, and what to say about it. Every line that fails a request gets a
// cause; the answer to the client is chosen from the causes, so it says what really happened.
//
// A cause is { kind, label, provider, ... }:
//   connection   the service couldn't be reached (never the line's fault)
//   server       the service answered with an error of its own: { status }
//   network      something on the way refused the request before it reached the service
//   busy         asked too often just now: { seconds }
//   limit        the account is at its limit: { until } when the time is known
//   signed-out   the account has to sign in again
//   blocked      the account isn't allowed to be used this way: { detail }
//   no-credit    the API key's credit ran out
//   spend-limit  the API key reached a spending limit somebody set
//   quota        the API key used up its quota, which renews by itself
//   bad-key      the service doesn't accept the API key
//   other        anything else: { detail }
//
// The words here are for people: no error codes from the network, no "upstream". Those go to
// the log.

const providers = require('./providers');

const CONSOLE = { anthropic: 'the Anthropic Console', openai: "OpenAI's billing page", gemini: 'Google AI Studio' };
const nameOf = (item) => providers.of(item).name;
// "Backup key" stays "Backup key", and a key called "Personal" is "The key Personal".
const keyName = (label, start = true) => (/\bkey\b/i.test(label) ? String(label) : `${start ? 'The' : 'the'} key ${label}`);

const DAY = 24 * 3600000;
// "3:50 PM", "tomorrow at 7:00 PM", "Friday at 7:00 PM" or "January 8 at 7:00 PM".
function clock(at, now = Date.now()) {
  const d = new Date(at);
  const time = d.toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' }).replace(/\u202f/g, ' ');
  const midnight = new Date(now);
  midnight.setHours(0, 0, 0, 0);
  const days = Math.floor((new Date(at).setHours(0, 0, 0, 0) - midnight.getTime()) / DAY + 0.5);
  if (days <= 0) return time;
  if (days === 1) return `tomorrow at ${time}`;
  if (days < 7) return `${d.toLocaleDateString('en-US', { weekday: 'long' })} at ${time}`;
  return `${d.toLocaleDateString('en-US', { month: 'long', day: 'numeric' })} at ${time}`;
}

// "until 3:50 PM", but "until tomorrow at 7:00 PM"; "back at 3:50 PM", but "back tomorrow at …".
const until = (at, now) => `until ${clock(at, now)}`;
const back = (at, now) => (/^\d/.test(clock(at, now)) ? `at ${clock(at, now)}` : clock(at, now).replace(/^(\w+day|[A-Z]\w+ \d+) /, 'on $1 '));

const MINUTE = 60000;
const known = (c) => Boolean(c.kind === 'limit' && c.until && c.until > Date.now() - MINUTE);

function sentence(c, now) {
  const service = c.provider || 'the service';
  switch (c.kind) {
    case 'server':
      return `${service} is having problems (error ${c.status}). This is not your account.`;
    case 'network':
      return `Something on your network stopped the request before it reached ${service}. Check your VPN, proxy or firewall.`;
    case 'busy':
      return `${c.label} was asked too often just now. Trying again in ${c.seconds} seconds.`;
    case 'limit':
      return known(c) ? `${c.label} is at its limit ${until(c.until, now)}.` : `${c.label} is at its limit. It's checked again every few minutes.`;
    case 'signed-out':
      return `${c.label} is signed out. Sign in again in claude-nonstop.`;
    case 'blocked':
      return `${c.label} can't be used: ${service} doesn't allow it for this account${c.detail ? ` (${trimEnd(c.detail)})` : ''}. Pause it in claude-nonstop, or ask whoever manages the account.`;
    case 'no-credit':
      return `${keyName(c.label)} has no credit left. Add credit in ${CONSOLE[c.providerId] || CONSOLE.anthropic}.`;
    case 'spend-limit':
      return `${keyName(c.label)} reached its spending limit. Raise the limit in ${CONSOLE[c.providerId] || CONSOLE.anthropic}.`;
    case 'quota':
      return `${keyName(c.label)} used up its quota for now. It renews by itself, or turn on billing in ${CONSOLE[c.providerId] || CONSOLE.gemini}.`;
    case 'bad-key':
      return `${service} didn't accept ${keyName(c.label, false)}. It may have been deleted or replaced. Add a new one in claude-nonstop.`;
    case 'connection':
      return `Can't reach ${service} right now, though your internet works.`;
    default:
      return `${c.label} couldn't answer${c.detail ? `: ${trimEnd(c.detail)}` : ''}.`;
  }
}

const trimEnd = (t) => String(t || '').trim().replace(/[.\s]+$/, '').slice(0, 200);

// What's said about the connection itself. `link` is what link.lost() found.
function connectionText({ kind, service, certificate } = {}, { waiting = true } = {}) {
  if (certificate) return `Can't make a secure connection to ${service || 'the service'}. A Wi-Fi sign-in page, an antivirus or a proxy may be in the way.`;
  if (kind === 'service') return `Can't reach ${service} right now, though your internet works.${waiting ? ' claude-nonstop keeps trying.' : ''}`;
  return `No internet connection.${waiting ? " claude-nonstop will send this again when you're back online." : ''}`;
}

// The most useful first: what passes by itself soonest, then what you can fix.
const ORDER = ['connection', 'network', 'server', 'busy', 'limit', 'signed-out', 'no-credit', 'spend-limit', 'quota', 'bad-key', 'blocked', 'other'];

// Everything there is to say, one short line for each. Limits come soonest first, and after the
// first one only say when they're back.
function text(causes, { link = null, now = Date.now() } = {}) {
  const lines = [];
  const seen = new Set();
  const add = (line) => {
    if (!seen.has(line) && seen.add(line)) lines.push(line);
  };
  const sorted = [...causes].sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind));
  const limits = sorted.filter((c) => c.kind === 'limit').sort((a, b) => (known(a) ? a.until : Infinity) - (known(b) ? b.until : Infinity));
  let saidLimits = false;
  for (const c of sorted) {
    if (c.kind === 'connection') add(connectionText(link || { kind: 'service', service: c.provider }));
    else if (c.kind === 'limit') {
      if (saidLimits) continue;
      saidLimits = true;
      const rest = limits.slice(1).map((l) => (known(l) ? `${l.label} is back ${back(l.until, now)}.` : `${l.label} is at its limit too.`));
      add([sentence(limits[0], now), ...rest].join(' '));
    } else add(sentence(c, now));
  }
  return lines.join('\n');
}

// The cause behind an account's failed check, { ok, reason, until } as state.js keeps it.
function fromAccount(account, check) {
  const reason = (check && check.reason) || '';
  const base = { label: account.label, id: account.id, provider: nameOf(account), providerId: providers.of(account).id };
  const kind = require('./accounts').kindOf(reason);
  if (kind === 'limit') return { ...base, kind, until: (check && check.until) || null };
  if (kind === 'server') return { ...base, kind, status: Number((/\b(5\d\d)\b/.exec(reason) || [])[1]) || 500 };
  // The provider's own words, without what our records put before them.
  if (kind === 'blocked' || kind === 'other') return { ...base, kind, detail: reason.replace(/^(sign-in refused|usage limit reached): /, '') };
  return { ...base, kind };
}

// The cause behind an API key's failed check, { verdict, status, detail } as state.js keeps it.
function fromKey(entry, check) {
  const base = { label: entry.label, id: entry.id, provider: nameOf(entry), providerId: providers.of(entry).id };
  const { verdict, status = 0, detail = '' } = check || {};
  if (verdict === 'refused') return { ...base, kind: 'bad-key' };
  if (verdict === 'used-up') {
    if (/usage limits?|spend(ing)? limit/i.test(detail)) return { ...base, kind: 'spend-limit' };
    return { ...base, kind: base.providerId === 'gemini' ? 'quota' : 'no-credit' };
  }
  if (!status) return { ...base, kind: 'connection' };
  if (status >= 500) return { ...base, kind: 'server', status };
  return { ...base, kind: 'other', detail };
}

const only = (causes, ...kinds) => causes.every((c) => kinds.includes(c.kind));
const has = (causes, kind) => causes.some((c) => c.kind === kind);

// The status and error type for these causes. They were chosen by running Claude Code and the VS
// Code extension against each one (native/spec/connection.md): all show the message, and only the
// ones worth sending again are sent again.
//   503  the connection, after the wait: sent again by the client
//   5xx  the service's own error, as it was
//   429  every account at its limit: not sent again, since it would only fail again
//   402  billing_error, only when an API key is truly out of credit
//   424  something to fix first (signed out, a key not accepted, nothing switched on). Not 401
//        or 403: Claude Code puts "Failed to authenticate" before those, and VS Code offers its
//        own sign-in, which isn't the one that's missing.
function reply(causes, { link = null, empty = null } = {}) {
  const once = { 'x-should-retry': 'false' };
  if (!causes.length) return { status: 424, type: 'api_error', headers: once, message: empty || nothingToUse() };
  const message = text(causes, { link });
  if (has(causes, 'connection')) return { status: 503, type: 'api_error', headers: { 'retry-after': '1' }, message };
  const server = causes.find((c) => c.kind === 'server');
  if (server) return { status: server.status, type: server.status === 529 ? 'overloaded_error' : 'api_error', headers: {}, message };
  if (has(causes, 'network')) return { status: 503, type: 'api_error', headers: { 'retry-after': '5' }, message };
  const busy = causes.filter((c) => c.kind === 'busy').map((c) => c.seconds);
  if (busy.length) return { status: 429, type: 'rate_limit_error', headers: { 'retry-after': String(Math.min(...busy)) }, message };
  if (has(causes, 'limit')) {
    const at = causes.filter(known).map((c) => c.until);
    return { status: 429, type: 'rate_limit_error', headers: once, message, resetsAt: at.length ? Math.min(...at) : null };
  }
  if (has(causes, 'no-credit')) return { status: 402, type: 'billing_error', headers: once, message };
  if (only(causes, 'spend-limit', 'quota')) return { status: 429, type: 'rate_limit_error', headers: once, message };
  return { status: 424, type: 'api_error', headers: once, message };
}

// What a check of one line found, in one sentence, for the button that asked and for `status`.
// `connection` is what link.js knows, for a check that couldn't be made.
function aboutCheck(type, item, check, connection = null) {
  if (!check) return `${item.label} hasn't been checked yet.`;
  if (type === 'account' ? check.ok : check.verdict === 'ok') return type === 'account' ? `${item.label} has usage left.` : `${keyName(item.label)} works.`;
  const cause = type === 'account' ? fromAccount(item, check) : fromKey(item, check);
  if (cause.kind === 'connection') return `${connectionText(connection || { kind: 'internet' }, { waiting: false })} ${item.label} wasn't checked, and nothing about it changed.`;
  if (cause.kind === 'other' && type === 'key') return `${keyName(item.label)} stays in use. ${cause.provider} said: ${trimEnd(cause.detail) || `error ${check.status}`}.`;
  return sentence(cause);
}

// What a line's last check means for whoever looks at it, or null when nothing is wrong with
// it: { kind, until, text }. A check that failed because of the connection says nothing.
function problem(type, item, check) {
  if (!check || (type === 'account' ? check.ok : check.verdict === 'ok' || check.verdict === 'keep')) return null;
  const cause = type === 'account' ? fromAccount(item, check) : fromKey(item, check);
  if (cause.kind === 'connection' || cause.kind === 'server') return null;
  // A limit that has ended since.
  if (cause.until && !known(cause)) return null;
  return { kind: cause.kind, until: cause.until || null, text: sentence(cause) };
}

// An error from talking to `what`, in plain words. The original belongs in the log.
function plain(err, what) {
  const message = String((err && err.message) || err || '');
  if (require('./link').isConnectionError(err || {}) || /^HTTP 0$/.test(message)) return `${what} couldn't be reached. Check your internet connection, then try again.`;
  const status = /^HTTP (\d{3})$/.exec(message);
  if (status) return Number(status[1]) >= 500 ? `${what} is having problems (error ${status[1]}). Try again in a few minutes.` : `${what} didn't accept that (error ${status[1]}).`;
  return message;
}

// Nothing could even be tried.
function nothingToUse({ any = false, named = null } = {}) {
  if (named === 'account') return "The account this session runs on was paused or removed. Turn it back on in claude-nonstop, or start a new session.";
  if (named === 'keys') return 'The API keys this session runs on were paused or removed. Turn one back on in claude-nonstop, or start a new session.';
  if (any) return 'Every account and API key is paused. Turn one back on in claude-nonstop.';
  return "There's no account or API key to use yet. Add one in claude-nonstop.";
}

module.exports = { aboutCheck, problem, plain, fromAccount, fromKey, text, reply, sentence, connectionText, nothingToUse, clock, nameOf, keyName };
