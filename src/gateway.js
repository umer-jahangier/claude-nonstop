'use strict';

// The local gateway, at http://127.0.0.1:43117/v1/*. It takes requests in three formats
// (translate/index.js) and sends each one out on the first line in your order that can
// answer, whatever service that line is on:
//
//   An Anthropic line: a Claude subscription sign-in (the request goes out as Claude Code,
//   which that sign-in requires) or a Claude API key (as plain API: every Claude Code
//   signal is dropped from the headers and the system prompt, so API credit covers it).
//
//   An OpenAI line: a ChatGPT subscription sign-in (the request goes to the Codex backend,
//   as Codex, which that sign-in requires) or an OpenAI API key (plain API).
//
// A request whose format matches the line's service goes through as it came; one that
// doesn't is translated on the way out and the answer translated on the way back, so Claude
// Code can run on a ChatGPT account and Codex on a Claude one. A request for a model from
// the other service's family goes to that line's default model (`models` in config.json).
//
// Two kinds of request keep their old meaning: a terminal Claude Code session on API keys
// names its keys (x-claude-nonstop-keys), and a request already signed in to a Claude.ai
// account (a subscription token as its bearer) passes straight through to Anthropic.

const crypto = require('crypto');
const http = require('http');
const https = require('https');
const providers = require('./providers');
const translate = require('./translate');
const relay = require('./relay');
const events = require('./events');
const state = require('./state');
const accounts = require('./accounts');
const usage = require('./usage');
const openaiAuth = require('./openai-auth');
const chatgptModels = require('./chatgpt-models');
const googleAuth = require('./google-auth');
const bridge = require('./bridge');
const { log } = require('./files');

// Logged once, the first time a Google-account request goes out through the Antigravity bridge.
let bridgeAnnounced = false;

// What a Claude subscription sign-in needs to be accepted: Claude Code's identity and betas.
const CLI_USER_AGENT = 'claude-cli/2.1.310 (external, cli)';
const OAUTH_BETA = 'oauth-2025-04-20';
// A subscription sign-in accepts only Claude Code's own requests: the system prompt has to
// begin with this line, or Anthropic answers 429 "Error". Claude Code's requests carry it;
// the desktop app's startup probe doesn't, so the gateway puts it first when it's missing.
const CLAUDE_CODE_SYSTEM = "You are Claude Code, Anthropic's official CLI for Claude.";
const ANTHROPIC_VERSION = '2026-10-21';

// Accounts refused for a passing rate limit, by id: skipped until this time (ms).
const busyUntil = new Map();
const MAX_BODY = 64 * 1024 * 1024;
const MAX_ERROR_BODY = 4 * 1024 * 1024;
const KEYS_HEADER = 'x-claude-nonstop-keys';
// A terminal Claude Code session on one account line (a ChatGPT account, which has no Claude
// Code sign-in of its own) names it: "account:<id>".
const LINE_HEADER = 'x-claude-nonstop-line';
// Hop-by-hop headers and the client's own credentials never go upstream.
const DROP_REQUEST = new Set([
  'connection', 'keep-alive', 'proxy-authenticate', 'proxy-authorization',
  'te', 'trailer', 'transfer-encoding', 'upgrade', 'host', 'content-length',
  'accept-encoding', 'authorization', 'x-api-key', KEYS_HEADER, LINE_HEADER,
]);
// The client's own identity, replaced by the line's on every request.
const IDENTITY = new Set(['user-agent', 'x-app', 'originator', 'session_id', 'chatgpt-account-id', 'openai-beta', 'openai-organization', 'openai-project', 'x-stainless-lang', 'x-stainless-package-version', 'x-stainless-os', 'x-stainless-arch', 'x-stainless-runtime', 'x-stainless-runtime-version', 'x-stainless-retry-count', 'x-stainless-timeout', 'x-stainless-helper-method']);
// Only hop-by-hop headers are dropped from a request on a Claude.ai sign-in; the sign-in stays.
const DROP_PASSTHROUGH = new Set([
  'connection', 'keep-alive', 'proxy-authenticate', 'proxy-authorization',
  'te', 'trailer', 'transfer-encoding', 'upgrade', 'host', 'content-length',
  'accept-encoding', KEYS_HEADER, LINE_HEADER,
]);
const DROP_RESPONSE = new Set([
  'connection', 'keep-alive', 'transfer-encoding', 'content-length',
]);
const agents = {
  'http:': new http.Agent({ keepAlive: true }),
  'https:': new https.Agent({ keepAlive: true }),
};

function keysFor(req, cfg, all) {
  const order = relay.keyOrder(cfg, all);
  const named = req.headers[KEYS_HEADER];
  if (!named) return order;
  const ids = new Set(String(named).split(',').map((s) => s.trim()).filter(Boolean));
  return order.filter((k) => ids.has(k.id));
}

function sameToken(given, expected) {
  if (!given || !expected) return false;
  const a = Buffer.from(String(given));
  const b = Buffer.from(String(expected));
  return a.length === b.length && crypto.timingSafeEqual(a, b);
}

function clientToken(req) {
  const auth = String(req.headers.authorization || '');
  return req.headers['x-api-key'] ||
    (/^bearer /i.test(auth) ? auth.slice(7).trim() : '');
}

// A Claude.ai subscription sign-in (Claude Code's OAuth token), not the gateway token.
const isAccountToken = (token) => /^sk-ant-oat/.test(String(token || ''));

// A terminal Claude Code session names the keys or the account it runs on; the desktop app sends no such header.
const isSession = (req) => Boolean(req.headers[KEYS_HEADER] || req.headers[LINE_HEADER]);

// The account line a session named, if any.
function lineFor(req, cfg) {
  const named = String(req.headers[LINE_HEADER] || '').trim();
  const m = /^account:(.+)$/.exec(named);
  if (!m) return null;
  const account = cfg.accounts.find((a) => a.id === m[1] && a.enabled !== false);
  return account ? [{ kind: 'account', item: account }] : [];
}

// Whether the client speaks OpenAI's formats, for the few answers the gateway writes itself
// before it has seen a body (the model list, an error on a path it doesn't know).
const speaksOpenAI = (req) => !req.headers['anthropic-version'] && !req.headers['x-api-key'] && /^\/v1\/(chat|responses|models)/.test(req.url || '');

function sendJson(res, status, body) {
  const text = JSON.stringify(body);
  res.writeHead(status, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(text) });
  res.end(text);
}

// An error in the client's own format. `format` may be a translate format or null.
function sendError(res, status, type, message, format = null) {
  sendJson(res, status, translate.errorBody(format || 'messages', type, message));
}

function readBody(stream, limit) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let size = 0;
    let settled = false;
    stream.on('data', (chunk) => {
      if (settled) return;
      size += chunk.length;
      if (size > limit) {
        settled = true;
        reject(new Error('too large'));
        stream.destroy();
        return;
      }
      chunks.push(chunk);
    });
    stream.on('end', () => {
      if (settled) return;
      settled = true;
      resolve(Buffer.concat(chunks));
    });
    stream.on('error', (error) => {
      if (settled) return;
      settled = true;
      reject(error);
    });
    stream.on('close', () => {
      if (settled) return;
      settled = true;
      reject(new Error('request stream closed early'));
    });
  });
}

function splitBetas(value) {
  return [...new Set(String(value || '').split(',').map((b) => b.trim()).filter(Boolean))];
}

// The client's headers without its identity, credentials or Claude Code's betas.
function stripped(headers) {
  const out = {};
  for (const [name, value] of Object.entries(headers)) {
    const lower = name.toLowerCase();
    if (!DROP_REQUEST.has(lower) && !IDENTITY.has(lower)) out[lower] = value;
  }
  const betas = splitBetas(out['anthropic-beta']).filter((b) => !/^oauth-/i.test(b) && !/^claude-code(?:-|$)/i.test(b));
  if (betas.length) out['anthropic-beta'] = betas.join(',');
  else delete out['anthropic-beta'];
  out['accept-encoding'] = 'identity';
  return out;
}

// The headers for a request going out on an Anthropic line: Anthropic's own headers from
// the client when it spoke Anthropic's format, bare essentials otherwise.
function anthropicBase(headers, sameFormat) {
  const out = sameFormat ? stripped(headers) : { 'accept-encoding': 'identity' };
  out['content-type'] = 'application/json';
  if (!out['anthropic-version']) out['anthropic-version'] = ANTHROPIC_VERSION;
  return out;
}

// Claude Code's identity on a request going out on a subscription sign-in: the CLI user
// agent, x-app and the OAuth beta, which is what Claude Code itself sends on an account
// (the claude-code beta is refused there).
function claudeAccountHeaders(headers, sameFormat, token, length, { asClaudeCode = true } = {}) {
  const out = anthropicBase(headers, sameFormat);
  out['anthropic-beta'] = [OAUTH_BETA, ...splitBetas(out['anthropic-beta'])].join(',');
  if (asClaudeCode) {
    out['user-agent'] = CLI_USER_AGENT;
    out['x-app'] = 'cli';
  }
  out.authorization = `Bearer ${token}`;
  out['content-length'] = String(length);
  return out;
}

// Headers for a request going out on a Claude API key: an ordinary API request, with no
// client identity at all, so it's billed as plain API use.
function claudeKeyHeaders(headers, sameFormat, key, length) {
  const out = anthropicBase(headers, sameFormat);
  out['x-api-key'] = key;
  out['content-length'] = String(length);
  return out;
}

// Headers for a request going out on an OpenAI API key.
function openaiKeyHeaders(headers, sameFormat, key, length) {
  const out = sameFormat ? stripped(headers) : { 'accept-encoding': 'identity' };
  delete out['anthropic-version'];
  delete out['anthropic-beta'];
  out['content-type'] = 'application/json';
  out.authorization = `Bearer ${key}`;
  out['content-length'] = String(length);
  return out;
}

// Headers for a request going out on a ChatGPT sign-in: Codex's identity, nothing of the client's.
function chatgptHeaders(creds, length) {
  return { ...providers.openai.accountHeaders(creds), 'content-type': 'application/json', 'accept-encoding': 'identity', 'content-length': String(length) };
}

// Headers for a request to Gemini: an API key, or a Google sign-in going to Code Assist as
// Antigravity does. Antigravity (the account path) sends no Accept header — ?alt=sse already asks
// for the stream — so it's left off there; the API-key path keeps it. (Antigravity also gzips the
// body and accepts gzip; claude-nonstop sends it uncompressed with identity, which it can read as
// a plain stream.)
function geminiHeaders({ key, token }, length) {
  return {
    ...(key
      ? { 'x-goog-api-key': key, accept: 'text/event-stream' }
      : { authorization: `Bearer ${token}`, 'user-agent': googleAuth.userAgent() }),
    'content-type': 'application/json',
    'accept-encoding': 'identity',
    'content-length': String(length),
  };
}

// --------------------------------------------------------------- bodies

// Reasoning another provider produced comes back to the client as a thinking block with no
// signature (Anthropic format) or a reasoning item with no encrypted content (Responses).
// The client keeps it in its history; sent back to Claude or OpenAI as it is, the request is
// refused (an invalid signature, an unknown item). Such blocks are dropped on the way out.
function withoutForeignReasoning(body, format) {
  const text = body.toString('utf8');
  if (format === 'messages' ? !/"type"\s*:\s*"thinking"/.test(text) : !/"type"\s*:\s*"reasoning"/.test(text)) return body;
  let j;
  try {
    j = JSON.parse(text);
  } catch {
    return body;
  }
  let changed = false;
  if (format === 'messages') {
    for (const m of Array.isArray(j.messages) ? j.messages : []) {
      if (!Array.isArray(m.content)) continue;
      const kept = m.content.filter((p) => !(p && p.type === 'thinking' && !p.signature));
      if (kept.length !== m.content.length) {
        changed = true;
        m.content = kept.length ? kept : [{ type: 'text', text: '(continued)' }];
      }
    }
  } else if (Array.isArray(j.input)) {
    const kept = j.input.filter((i) => !(i && i.type === 'reasoning' && !i.encrypted_content));
    changed = kept.length !== j.input.length;
    j.input = kept;
  }
  return changed ? Buffer.from(JSON.stringify(j)) : body;
}

function parseJson(body) {
  try {
    const json = JSON.parse(body.toString('utf8'));
    return json && typeof json === 'object' && !Array.isArray(json) ? json : null;
  } catch {
    return null;
  }
}

// Which client sent a request. Codex (and any other client of OpenAI's formats) is never
// reshaped as Claude Code: its own instructions and tools are what its model must follow.
// Claude Code and the Claude desktop app speak Anthropic's format.
function clientOf(req, inbound) {
  const agent = String(req.headers['user-agent'] || '') + String(req.headers.originator || '');
  if (inbound === 'responses' || /codex/i.test(agent)) return 'codex';
  if (inbound === 'chat') return 'openai';
  return 'claude';
}

// A Claude.ai sign-in answers 429 to any request whose system prompt doesn't open with
// Claude Code's identity line as a block of its own (tried live: headers don't matter). For
// a client that isn't Claude Code the line is still sent, alone, followed by a note that it's
// only the connection's and the client's own instructions, so its model keeps to them.
const NOT_CLAUDE_CODE = 'The line above is required by the API connection only. Your actual identity, role, instructions and tools are the ones below: follow them, use only the tools provided, and do not describe yourself as Claude Code.';

function asSignInBody(body) {
  const json = parseJson(body);
  if (!json || !json.messages) return body;
  const sys = typeof json.system === 'string' ? [{ type: 'text', text: json.system }] : Array.isArray(json.system) ? json.system : [];
  json.system = [{ type: 'text', text: CLAUDE_CODE_SYSTEM }, { type: 'text', text: NOT_CLAUDE_CODE }, ...sys.filter((b) => b && b.text)];
  return Buffer.from(JSON.stringify(json));
}

// The request body as Claude Code would send it on a sign-in: the system prompt opens with
// Claude Code's identity line. Left alone when it already does, or isn't a JSON body.
function asClaudeCodeBody(body) {
  const json = parseJson(body);
  if (!json || !json.messages) return body;
  const block = { type: 'text', text: CLAUDE_CODE_SYSTEM };
  const sys = json.system;
  if (typeof sys === 'string') {
    if (sys.startsWith(CLAUDE_CODE_SYSTEM)) return body;
    json.system = sys ? [block, { type: 'text', text: sys }] : CLAUDE_CODE_SYSTEM;
  } else if (Array.isArray(sys)) {
    const first = sys[0];
    if (first && typeof first.text === 'string' && first.text.startsWith(CLAUDE_CODE_SYSTEM)) return body;
    json.system = [block, ...sys];
  } else {
    json.system = CLAUDE_CODE_SYSTEM;
  }
  return Buffer.from(JSON.stringify(json));
}

// The request body as an ordinary API request: Anthropic also reads Claude Code's identity
// from the system prompt, and bills it as Claude Code (which much API credit doesn't cover,
// so the key answers 400 "credit balance is too low"). Two blocks do it: the billing header
// Claude Code puts first, and a block that is exactly its identity line ("You are Claude
// Code, ..." or the Agent SDK's). The billing header is dropped (it says nothing to the
// model); the identity line is kept, joined to the text after it, where it no longer marks
// the request. Left alone when there's nothing to change, or it isn't a JSON body.
const BILLING_HEADER = /^x-anthropic-billing-header:/i;
const IDENTITY_LINE = /^You are (?:Claude Code|a Claude agent)\b[^\n]*\bAnthropic's\b[^\n]*\.$/;

function asPlainApiBody(body) {
  const json = parseJson(body);
  if (!json || json.system === undefined) return body;
  const sys = json.system;
  if (typeof sys === 'string') {
    if (!IDENTITY_LINE.test(sys)) return body;
    json.system = `${sys}\n`;
    return Buffer.from(JSON.stringify(json));
  }
  if (!Array.isArray(sys)) return body;
  const isText = (b) => b && b.type === 'text' && typeof b.text === 'string';
  let changed = false;
  const out = [];
  for (const block of sys) {
    if (isText(block) && BILLING_HEADER.test(block.text)) {
      changed = true;
      continue;
    }
    out.push(block);
  }
  for (let i = 0; i < out.length; i++) {
    const block = out[i];
    if (!isText(block) || !IDENTITY_LINE.test(block.text)) continue;
    changed = true;
    const next = out[i + 1];
    if (isText(next)) {
      out.splice(i, 2, { ...next, text: `${block.text}\n\n${next.text}` });
    } else {
      out[i] = { ...block, text: `${block.text}\n` };
    }
  }
  if (!changed) return body;
  json.system = out;
  return Buffer.from(JSON.stringify(json));
}

// A Google account's requests go to Code Assist as Antigravity, so they must look like
// Antigravity's — not the client's, which names the client (Claude Code's system prompt opens
// "You are Claude Code, Anthropic's official CLI …"). The client's own instructions are kept but
// moved into the first user turn, with the two blocks that mark them as Claude Code dropped (the
// billing header and the bare identity line, the same ones asPlainApiBody handles); the
// systemInstruction becomes Antigravity's own (google-auth.js). A Gemini API key isn't Antigravity,
// so it keeps the client's system prompt unchanged.
function deBrandSystem(system) {
  if (!system) return '';
  return String(system)
    .split('\n\n')
    .filter((b) => {
      const t = b.trim();
      return t && !BILLING_HEADER.test(t) && !IDENTITY_LINE.test(t);
    })
    .join('\n\n')
    .trim();
}
function asAntigravity(parsed) {
  const own = deBrandSystem(parsed.system);
  const messages = own ? [{ role: 'user', content: [{ type: 'text', text: own }] }, ...(parsed.messages || [])] : parsed.messages;
  return { ...parsed, system: googleAuth.agentSystem(), messages };
}

// The model a line answers a request with: the one asked for when it's from the line's own
// service, else the line's default (an alias in `modelAliases` is applied first).
// The effort set in Settings for this kind of line, when it applies to this request: one
// that thinks (Gemini models always do). Null leaves the client's own effort as it is.
// A Gemini thinking level a model refused, and the one it's asked at instead. Refusals are
// remembered (per kind of line and model) so the next request goes straight to that level.
const GEMINI_LOWER_LEVEL = { max: 'high', xhigh: 'high', medium: 'high', minimal: 'low' };
const geminiLevelRefused = new Set();
// How many times a Google account is asked again when it has no capacity just now, and how
// long it waits before asking the same model again.
const GEMINI_CAPACITY_TRIES = 3;
const GEMINI_CAPACITY_WAIT_MS = () => Number(process.env.CLAUDE_NONSTOP_GEMINI_RETRY_MS) || 1500;

function effortFor(provider, parsed, cfg) {
  const effort = cfg.efforts && cfg.efforts[provider.id];
  if (!effort || !(provider.efforts || []).some(([v]) => v === effort)) return null;
  return provider.id === 'gemini' || parsed.reasoning ? effort : null;
}

// The request as it goes out on a line, with that line's effort: the parsed form, the JSON
// and the raw body (each untouched when no effort is set).
function withLineEffort(effort, inbound, parsed, json, body) {
  if (!effort) return { parsed, json, body };
  const p = { ...parsed, reasoning: { ...(parsed.reasoning || {}), effort } };
  let j = json;
  if (inbound === 'messages') j = translate.FORMATS.messages.withEffort(json, effort);
  else if (inbound === 'responses') j = { ...json, reasoning: { ...(json.reasoning || {}), effort } };
  return { parsed: p, json: j, body: j === json ? body : Buffer.from(JSON.stringify(j)) };
}

function modelFor(requested, provider, cfg) {
  const aliases = cfg.modelAliases || {};
  const model = aliases[requested] || requested;
  if (translate.ir.family(model) === provider.id) return model;
  return (cfg.models && cfg.models[provider.id]) || provider.defaultModel;
}

// A Responses-API body for an OpenAI line, out of the client's own Responses request:
// the model mapped, nothing stored upstream, and (on a ChatGPT sign-in) always streamed, as
// the Codex backend requires. Fields the backend wouldn't take are dropped.
function asResponsesBody(json, model, { chatgpt }) {
  const out = { ...json, model, store: false };
  if (chatgpt) {
    out.stream = true;
    // The backend takes input only as a list of items.
    if (typeof out.input === 'string') out.input = [{ type: 'message', role: 'user', content: [{ type: 'input_text', text: out.input }] }];
    delete out.previous_response_id;
    delete out.service_tier;
    delete out.safety_identifier;
    delete out.user;
    delete out.metadata;
    delete out.max_tool_calls;
    delete out.truncation;
    delete out.background;
    // Sampling settings are refused too (tried live): the backend uses the model's own.
    delete out.temperature;
    delete out.top_p;
    const include = new Set([...(Array.isArray(out.include) ? out.include : []), 'reasoning.encrypted_content']);
    out.include = [...include];
    // Cached answers of another provider's reasoning can't be read here.
    if (Array.isArray(out.input)) out.input = out.input.filter((i) => !(i && i.type === 'reasoning' && !i.encrypted_content));
  }
  return Buffer.from(JSON.stringify(out));
}

// --------------------------------------------------------------- lines

// A Claude account the gateway can use right now: on, signed in, and not seen at its limit
// in the last while. Returns its token, or null with why not.
// A Claude.ai sign-in good for at least another minute.
const fresh = (creds) => Boolean(creds && (!creds.expiresAt || creds.expiresAt > Date.now() + 60000));

const limitedRecently = (account, cfg) => {
  const recent = state.load().accounts[account.id];
  return recent && !recent.ok && (accounts.isLimitReason(recent.reason) || accounts.isBlockedReason(recent.reason)) && Date.now() - recent.at < cfg.accountRecheckMinutes * 60000 ? recent.reason : null;
};

// An account's sign-in token, renewed first when it has expired. The gateway only reads
// tokens; Claude Code renews them when it runs. On a computer where nothing else runs Claude
// Code under an account (a server, say), its token would stay expired and the account would
// be passed over for good, so the gateway runs Claude Code's quick usage check under that
// account, which renews the token the normal way, and reads it again.
// evenIfLimited: for work that spends none of the account's usage (reading its cloud
// sessions, say), an account at its limit still hands out its token.
async function claudeToken(account, cfg, { evenIfLimited = false } = {}) {
  const limited = !evenIfLimited && limitedRecently(account, cfg);
  if (limited) return { token: null, why: limited };
  let creds = usage.readCredentials(account);
  if (!creds) return { token: null, why: 'no sign-in token found' };
  if (!fresh(creds)) {
    log(`gateway: ${account.label}: sign-in token expired, renewing it`);
    await require('./checks').account(account);
    const nowLimited = !evenIfLimited && limitedRecently(account, cfg);
    if (nowLimited) return { token: null, why: nowLimited };
    creds = usage.readCredentials(account);
    if (!fresh(creds)) return { token: null, why: 'sign-in token expired and could not be renewed (sign in to this account again)' };
  }
  return { token: creds.token, why: '' };
}

// Keeps every Claude.ai sign-in alive: one about to expire is renewed through Claude Code's
// one-word usage check, so a request never waits for it and no account needs signing in
// again. Paused accounts and accounts at their limit are kept alive too: Claude Code renews
// the sign-in before it asks, even when the answer is a limit. Nothing is spent on a
// sign-in that still has time left, so each account costs about one tiny request per
// sign-in lifetime (a few a day). ChatGPT sign-ins renew themselves (openai-auth.js).
async function renewExpiring(cfg) {
  for (const account of cfg.accounts) {
    if ((account.provider || 'anthropic') !== 'anthropic') continue;
    const creds = usage.readCredentials(account);
    if (creds && creds.expiresAt && creds.expiresAt < Date.now() + 10 * 60000) {
      log(`gateway: ${account.label}: sign-in token expires soon, renewing it`);
      await require('./checks').account(account);
    }
  }
}

// A Google account the gateway can use right now: its sign-in and Code Assist project.
async function geminiCredentials(account, cfg) {
  const recent = state.load().accounts[account.id];
  if (recent && !recent.ok && accounts.isLimitReason(recent.reason) && Date.now() - recent.at < cfg.accountRecheckMinutes * 60000) return { creds: null, why: recent.reason };
  try {
    const creds = await googleAuth.current(account.id);
    return creds ? { creds, why: '' } : { creds: null, why: 'not signed in' };
  } catch (err) {
    return { creds: null, why: `sign-in could not be renewed: ${err.message}` };
  }
}

// A ChatGPT account the gateway can use right now, with a sign-in good for a while.
async function chatgptCredentials(account, cfg) {
  const recent = state.load().accounts[account.id];
  if (recent && !recent.ok && accounts.isLimitReason(recent.reason) && Date.now() - recent.at < cfg.accountRecheckMinutes * 60000) {
    return { creds: null, why: recent.reason };
  }
  try {
    const creds = await openaiAuth.current(account.id);
    if (!creds) return { creds: null, why: 'not signed in' };
    return { creds, why: '' };
  } catch (err) {
    return { creds: null, why: `sign-in could not be renewed: ${err.message}` };
  }
}

// Headers for a request on a Claude.ai sign-in: exactly as sent, sign-in and identity included.
function passthroughHeaders(headers, length) {
  const out = {};
  for (const [name, value] of Object.entries(headers)) {
    const lower = name.toLowerCase();
    if (!DROP_PASSTHROUGH.has(lower)) out[lower] = value;
  }
  out['accept-encoding'] = 'identity';
  if (length !== undefined && length !== null) out['content-length'] = String(length);
  return out;
}

function responseHeaders(headers, length) {
  const out = {};
  for (const [name, value] of Object.entries(headers)) {
    if (!DROP_RESPONSE.has(name.toLowerCase())) out[name] = value;
  }
  if (length !== undefined) out['content-length'] = String(length);
  return out;
}

function forward(url, method, body, headers) {
  return new Promise((resolve) => {
    let target;
    try {
      target = new URL(url);
    } catch (error) {
      resolve({ error });
      return;
    }
    const lib = target.protocol === 'https:' ? https :
      target.protocol === 'http:' ? http : null;
    if (!lib) {
      resolve({ error: new Error(`Unsupported protocol: ${target.protocol}`) });
      return;
    }
    let settled = false;
    const finish = (value) => {
      if (settled) return;
      settled = true;
      resolve(value);
    };
    const upstream = lib.request(target, { method, headers, agent: agents[target.protocol] }, (res) => finish({ res, upstream }));
    upstream.on('error', (error) => finish({ error }));
    upstream.end(body.length ? body : undefined);
  });
}

// A request on a Claude.ai sign-in, sent to Anthropic exactly as it came and answered as is.
async function passthrough(cfg, req, res, body) {
  const { res: upRes, upstream, error } = await forward(`${cfg.upstream}${req.url}`, req.method, body, passthroughHeaders(req.headers, body.length));
  if (error) {
    log(`gateway: upstream connection failed: ${error.message}`);
    if (!res.destroyed && !res.headersSent) {
      sendError(res, 502, 'api_error',
        `claude-nonstop gateway could not reach ${cfg.upstream}: ${error.message}`);
    }
    return;
  }
  log(`gateway: Claude.ai account request passed through (HTTP ${upRes.statusCode})`);
  pipe(res, upRes, upstream);
}

function pipe(res, upRes, upstream) {
  if (res.destroyed || res.headersSent) {
    upstream.destroy();
    return;
  }
  res.writeHead(upRes.statusCode, responseHeaders(upRes.headers));
  upRes.pipe(res);
  res.on('close', () => {
    if (!res.writableFinished) upstream.destroy();
  });
}

// Hands an upstream answer to the client in the client's own format. Same format and the
// same streaming either side: the bytes go through untouched. Otherwise the answer is read
// (whole, or event by event) and written again as the client asked.
function deliver(res, upRes, upstream, { inbound, wire, clientStream, upstreamStream, model, includeUsage, toolKinds = {} }) {
  if (inbound === wire && clientStream === upstreamStream) {
    pipe(res, upRes, upstream);
    return;
  }
  if (res.destroyed || res.headersSent) {
    upstream.destroy();
    return;
  }
  res.on('close', () => {
    if (!res.writableFinished) upstream.destroy();
  });
  const headers = { 'cache-control': 'no-cache' };
  const requestId = upRes.headers['request-id'] || upRes.headers['x-request-id'];
  if (requestId) headers['request-id'] = String(requestId);
  if (!upstreamStream) {
    // A whole answer came back; the client gets it whole or as a stream of its own format.
    readBody(upRes, MAX_BODY).then((buf) => {
      const json = parseJson(buf);
      if (!json) {
        sendError(res, 502, 'api_error', 'claude-nonstop gateway: the answer could not be read.', inbound);
        return;
      }
      const answer = translate.readAnswer(wire, json);
      if (!clientStream) {
        sendJson(res, 200, translate.writeAnswer(inbound, answer, { model, toolKinds }));
        return;
      }
      res.writeHead(200, { ...headers, 'content-type': 'text/event-stream; charset=utf-8' });
      const write = translate.streamWriter(inbound, { model, includeUsage, toolKinds });
      for (const event of translate.ir.eventsOf(answer)) res.write(write(event));
      res.end();
    }).catch(() => {
      if (!res.headersSent) sendError(res, 502, 'api_error', 'claude-nonstop gateway: the answer could not be read.', inbound);
      else res.end();
    });
    return;
  }
  const read = translate.streamReader(wire);
  if (clientStream) {
    res.writeHead(200, { ...headers, 'content-type': 'text/event-stream; charset=utf-8' });
    const write = translate.streamWriter(inbound, { model, includeUsage, toolKinds });
    let stopped = false;
    upRes.on('data', (chunk) => {
      for (const event of read(chunk)) {
        if (event.type === 'stop' || event.type === 'error') stopped = true;
        res.write(write(event));
      }
    });
    upRes.on('end', () => {
      if (!stopped) res.write(write({ type: 'stop', stopReason: 'end_turn' }));
      res.end();
    });
    upRes.on('error', () => {
      if (!stopped) res.write(write({ type: 'error', message: 'the upstream stream ended early' }));
      res.end();
    });
    return;
  }
  // The client wanted the whole answer; the upstream only streams.
  const collect = translate.ir.collector();
  collect.push({ type: 'start', id: null, model });
  upRes.on('data', (chunk) => {
    for (const event of read(chunk)) collect.push(event);
  });
  const finish = () => {
    const { answer, error } = collect.result();
    if (error && !answer.content.length) {
      sendError(res, 502, 'api_error', error.message, inbound);
      return;
    }
    sendJson(res, 200, translate.writeAnswer(inbound, answer, { model, toolKinds }));
  };
  upRes.on('end', finish);
  upRes.on('error', finish);
}

// --------------------------------------------------------------- the model list

// Every model the lines in use can answer for, in the client's own list format. Answered by
// the gateway itself: the lists are well known, and asking a line would spend its attention.
// The models on offer, the service of the line in use first: a tool that reads this list
// shows that service's models at the top.
function sendModels(req, res, cfg, allKeys) {
  const active = relay.active(cfg, allKeys);
  const used = new Set(active.map((l) => providers.of(l.item).id));
  const ids = used.size ? [...used] : ['anthropic'];
  const first = active.length ? providers.of(active[0].item).id : 'anthropic';
  const models = [];
  const seen = new Set();
  const add = (id, name, provider) => {
    if (!seen.has(id) && seen.add(id)) models.push([id, name, provider]);
  };
  for (const id of [first, ...Object.keys(providers.PROVIDERS).filter((x) => x !== first)]) {
    if (!ids.includes(id)) continue;
    for (const [m, name] of require('./models').list(id)) add(m, name, id);
    // What each ChatGPT sign-in's backend listed last.
    if (id === 'openai') for (const a of cfg.accounts) if (a.kind === 'chatgpt' && a.enabled !== false) for (const m of chatgptModels.known(a.id) || []) add(m.slug, m.name, 'openai');
    // What each Google account offered last, Claude and GPT-OSS models through it included.
    if (id === 'gemini') for (const a of cfg.accounts) if (a.kind === 'gemini' && a.enabled !== false) for (const [m, name] of (state.load().googleModels[a.id] || {}).list || []) add(m, name, 'gemini');
  }
  sendJson(res, 200, translate.modelList(speaksOpenAI(req) ? 'openai' : 'messages', models));
}

// --------------------------------------------------------------- the walk

async function handle(req, res, ctx) {
  const { cfg, vault } = ctx.current();
  const token = clientToken(req);
  const account = isAccountToken(token);
  const inbound = translate.detect(req);
  if (!account && !sameToken(token, vault.gatewayToken)) {
    sendError(res, 401, 'authentication_error',
      'claude-nonstop gateway: missing or invalid gateway token.', speaksOpenAI(req) ? 'responses' : null);
    return;
  }

  let body;
  try {
    body = await readBody(req, MAX_BODY);
  } catch (error) {
    if (res.destroyed) return;
    sendError(res, error.message === 'too large' ? 413 : 400,
      error.message === 'too large' ? 'request_too_large' : 'invalid_request_error',
      error.message === 'too large'
        ? 'claude-nonstop gateway: request body too large.'
        : 'claude-nonstop gateway: could not read request body.', inbound);
    return;
  }

  // Signed in to a Claude.ai account: no key is spent, the request goes out as it came.
  if (account) {
    await passthrough(cfg, req, res, body);
    return;
  }

  if (inbound === 'models') {
    sendModels(req, res, cfg, vault.keys);
    return;
  }

  // Terminal Claude Code sessions on API keys name their keys; everything else walks the
  // whole order, accounts included.
  const desktop = !isSession(req);

  // A request the gateway doesn't translate (token counting, say) goes out as it came, on
  // the first Anthropic line.
  if (!inbound) {
    await rawAnthropic(req, res, ctx, body, desktop);
    return;
  }

  const json = parseJson(body);
  if (!json) {
    sendError(res, 400, 'invalid_request_error', 'claude-nonstop gateway: the request body is not JSON.', inbound);
    return;
  }
  let parsed;
  try {
    parsed = translate.readRequest(inbound, json);
  } catch (err) {
    sendError(res, 400, 'invalid_request_error', `claude-nonstop gateway: could not read the request: ${err.message}`, inbound);
    return;
  }
  const clientStream = Boolean(json.stream);
  const requested = String(json.model || '');
  const client = clientOf(req, inbound);
  // How the client declared each tool, so the answer's tool calls go back the same way.
  const toolKinds = inbound === 'responses' ? translate.FORMATS.responses.toolKinds(parsed) : {};

  const lines = [];
  const named = lineFor(req, cfg);
  if (named) lines.push(...named);
  else if (desktop) {
    for (const group of relay.groups(cfg, vault.keys)) {
      if (group.kind === 'account') lines.push({ kind: 'account', item: group.account });
      else for (const key of group.keys) lines.push({ kind: 'key', item: key });
    }
  } else {
    for (const key of keysFor(req, cfg, vault.keys)) lines.push({ kind: 'key', item: key });
  }

  let attempted = 0;
  // Seconds until an account refused only for a burst can be tried again.
  let busy = 0;
  let cooled = 0;
  let lastError = '';
  const fail = (status, type, message) => {
    if (!res.destroyed && !res.headersSent) sendError(res, status, type, message, inbound);
  };

  for (const line of lines) {
    const { item } = line;
    if (line.kind === 'account' && (busyUntil.get(item.id) || 0) > Date.now()) {
      busy = Math.max(busy, Math.ceil((busyUntil.get(item.id) - Date.now()) / 1000));
      log(`gateway: ${item.label}: rate limited for a few seconds; trying the next line`);
      continue;
    }
    const provider = providers.of(item);
    const wire = provider.wire;
    const model = modelFor(requested, provider, cfg);
    const sameFormat = inbound === wire && model === requested;
    // The request with this line's effort from Settings, if one is set and applies.
    const lineReq = withLineEffort(effortFor(provider, parsed, cfg), inbound, parsed, json, body);
    const chatgpt = line.kind === 'account' && provider.id === 'openai';
    const gemini = provider.id === 'gemini';
    // The Codex backend and Gemini are always asked for a stream; it's read back whole for a
    // client that wanted a whole answer.
    const upstreamStream = chatgpt || gemini ? true : clientStream;
    const label = item.label;

    // ---- what goes out, and where
    let outBody;
    let url;
    let headers;
    let creds = null;
    let chatgptModel = model;
    let geminiModel = model;
    let geminiAuth = null;
    const geminiFallbacks = [...providers.gemini.fallbackModels];
    // Times a Google account was asked again after "no capacity just now" (a 429 that isn't
    // its quota): once the same model after a moment, then the next models it offers.
    let capacityTries = 0;
    // A Gemini body for a model: plain for the Gemini API, wrapped for Code Assist. A thinking
    // level the model refused before goes a level lower.
    const geminiLevel = (m) => {
      let e = lineReq.parsed.reasoning && lineReq.parsed.reasoning.effort;
      while (e && GEMINI_LOWER_LEVEL[e] && geminiLevelRefused.has(`${line.kind}:${m}:${e}`)) e = GEMINI_LOWER_LEVEL[e];
      return e;
    };
    const geminiBody = (m) => {
      const e = geminiLevel(m);
      let parsed = e && e !== (lineReq.parsed.reasoning || {}).effort ? { ...lineReq.parsed, reasoning: { ...lineReq.parsed.reasoning, effort: e } } : lineReq.parsed;
      // A Gemini API key is plain API: the request goes out as the client sent it, in Gemini's wire
      // format. A Google account goes to Code Assist as Antigravity: Antigravity's own system
      // instruction with the client's instructions moved into the first user turn (asAntigravity),
      // the thinking level in Antigravity's form (agent), and Antigravity's full envelope — the
      // requestId, labels and sessionId that identify the conversation to Google (googleAuth.wrap).
      if (!geminiAuth.token) return Buffer.from(JSON.stringify(translate.writeRequest('gemini', parsed, { model: m })));
      const req = translate.writeRequest('gemini', asAntigravity(parsed), { model: m, agent: true });
      const modelEnum = (googleAuth.knownModels(geminiAuth.accountId) || []).find((x) => x.id === m)?.modelEnum || null;
      const identity = { ids: geminiAuth.convo, counts: googleAuth.agentCounts(parsed.messages), modelEnum, family: googleAuth.familyOf(m) };
      return Buffer.from(JSON.stringify(googleAuth.wrap(m, geminiAuth.project, req, identity)));
    };
    const geminiUrl = (m) => (geminiAuth.token ? `${googleAuth.codeAssistChat(geminiAuth.creds)}:streamGenerateContent?alt=sse` : `${providers.gemini.upstream(cfg)}/models/${encodeURIComponent(m)}:streamGenerateContent?alt=sse`);
    // Whatever format it came in, a request to the Codex backend is shaped the same way.
    const chatgptBody = (m) => asResponsesBody(inbound === 'responses' ? lineReq.json : translate.writeRequest('responses', { ...lineReq.parsed, stream: true }, { model: m, store: false, stream: true, includeEncrypted: true }), m, { chatgpt: true });
    if (line.kind === 'account' && provider.id === 'anthropic') {
      const { token: t, why } = await claudeToken(item, cfg);
      if (!t) {
        log(`gateway: ${label}: ${why}; trying the next line`);
        continue;
      }
      const messagesBody = sameFormat ? withoutForeignReasoning(lineReq.body, 'messages') : Buffer.from(JSON.stringify(translate.writeRequest('messages', lineReq.parsed, { model })));
      outBody = client === 'claude' ? asClaudeCodeBody(messagesBody) : asSignInBody(messagesBody);
      url = `${cfg.upstream}/v1/messages`;
      headers = claudeAccountHeaders(req.headers, sameFormat, t, outBody.length, { asClaudeCode: client === 'claude' });
    } else if (line.kind === 'account' && gemini) {
      const r = await geminiCredentials(item, cfg);
      if (!r.creds) {
        log(`gateway: ${label}: ${r.why}; trying the next line`);
        continue;
      }
      creds = r.creds;
      // The conversation's cascade and trajectory ids, derived from the client's session so they
      // stay the same across the turns of one conversation (Antigravity keeps them per conversation).
      const sessionKey = `${item.id}:${String(req.headers['x-claude-code-session-id'] || req.headers.session_id || '')}`;
      geminiAuth = { token: creds.accessToken, creds, project: creds.projectId, accountId: item.id, convo: googleAuth.convoIds(sessionKey) };
      // The account serves whatever its model list offers (Claude and GPT-OSS models too): the
      // model asked for when it's there, else the one picked in Settings.
      geminiModel = await googleAuth.pick(item.id, creds, { asked: (cfg.modelAliases || {})[requested] || requested, mapped: model, preferred: cfg.models && cfg.models.gemini });
      const offered = (googleAuth.knownModels(item.id) || []).map((m) => m.id);
      if (offered.length) geminiFallbacks.splice(0, geminiFallbacks.length, ...geminiFallbacks.filter((m) => offered.includes(m)), ...offered.filter((m) => /^gemini/.test(m) && !geminiFallbacks.includes(m)));
      outBody = geminiBody(geminiModel);
      url = geminiUrl(geminiModel);
      headers = geminiHeaders(geminiAuth, outBody.length);
    } else if (chatgpt) {
      const r = await chatgptCredentials(item, cfg);
      if (!r.creds) {
        log(`gateway: ${label}: ${r.why}; trying the next line`);
        continue;
      }
      creds = r.creds;
      // The Codex backend takes only the models on its own list for this account.
      chatgptModel = await chatgptModels.pick(model, item.id, creds, cfg);
      outBody = chatgptBody(chatgptModel);
      url = `${providers.openai.chatgptUpstream(cfg)}/responses`;
      headers = chatgptHeaders(creds, outBody.length);
    } else if (line.kind === 'key') {
      if (state.isCoolingDown(item.id, cfg.cooldownMinutes)) {
        cooled++;
        continue;
      }
      attempted++;
      if (gemini) {
        geminiAuth = { key: item.key };
        outBody = geminiBody(geminiModel);
        url = geminiUrl(geminiModel);
        headers = geminiHeaders(geminiAuth, outBody.length);
      } else if (provider.id === 'anthropic') {
        outBody = asPlainApiBody(sameFormat ? withoutForeignReasoning(lineReq.body, 'messages') : Buffer.from(JSON.stringify(translate.writeRequest('messages', lineReq.parsed, { model }))));
        url = `${cfg.upstream}/v1/messages`;
        headers = claudeKeyHeaders(req.headers, sameFormat, item.key, outBody.length);
      } else {
        // A Responses request for the model it named goes to OpenAI exactly as it came.
        outBody = inbound === 'responses' ? (sameFormat ? withoutForeignReasoning(lineReq.body, 'responses') : asResponsesBody(lineReq.json, model, { chatgpt: false })) : Buffer.from(JSON.stringify(translate.writeRequest('responses', lineReq.parsed, { model, store: false })));
        url = `${providers.openai.upstream(cfg)}/responses`;
        headers = openaiKeyHeaders(req.headers, sameFormat, item.key, outBody.length);
      }
    } else {
      continue;
    }

    // ---- send it, once more after renewing a ChatGPT sign-in that was refused
    let upRes;
    let upstream;
    let refreshed = false;
    for (let attempt = 0; ; attempt++) {
      // A retry (model fallback, thinking-level step-down, capacity wait) abandons the previous
      // upstream; close it so a bridge helper process is never left running.
      if (attempt > 0 && upstream) { try { upstream.destroy(); } catch { /* already gone */ } }
      // A Google account goes to Code Assist through the Antigravity transport bridge when it's
      // available, so the TLS and HTTP/2 fingerprints on the wire are the real client's (agy's),
      // not Node's. Everything else (and the bridge when it can't run) uses the Node transport.
      const viaBridge = gemini && geminiAuth && geminiAuth.token && /^https:/i.test(url) && bridge.ready();
      if (viaBridge && !bridgeAnnounced) {
        bridgeAnnounced = true;
        log('gateway: Google-account requests go out through the Antigravity bridge (agy-identical TLS/HTTP-2)');
      }
      const r = viaBridge
        ? await bridge.forward(url, 'POST', outBody, headers, { gzipRequest: false })
        : await forward(url, 'POST', outBody, headers);
      if (r.error) {
        // This service can't be reached right now; another line may be on another one.
        log(`gateway: ${label}: couldn't reach ${new URL(url).origin} (${r.error.message}); trying the next line`);
        lastError = `couldn't reach ${new URL(url).origin}: ${r.error.message}`;
        upRes = null;
        break;
      }
      upRes = r.res;
      upstream = r.upstream;
      if (gemini && [400, 403, 404, 429].includes(upRes.statusCode)) {
        // A model this line isn't given (a preview, say), or one whose quota is used up while
        // others' may not be: the next Gemini model.
        const text = (await readBody(upRes, MAX_ERROR_BODY).catch(() => Buffer.alloc(0))).toString('utf8');
        const level = geminiLevel(geminiModel);
        if (providers.gemini.isThinkingRefusal(upRes.statusCode, text) && GEMINI_LOWER_LEVEL[level]) {
          // Extra high is on some models only: the same model a level lower, remembered.
          geminiLevelRefused.add(`${line.kind}:${geminiModel}:${level}`);
          log(`gateway: ${label}: ${geminiModel} doesn't take thinking level ${level}; asking at ${GEMINI_LOWER_LEVEL[level]}`);
          outBody = geminiBody(geminiModel);
          headers = geminiHeaders(geminiAuth, outBody.length);
          continue;
        }
        let next = null;
        const quota429 = upRes.statusCode === 429 && providers.gemini.isQuota(text);
        if (providers.gemini.isModelRefusal(upRes.statusCode, text) || quota429) while (geminiFallbacks.length && (next = geminiFallbacks.shift()) === geminiModel) next = null;
        if (next) {
          log(`gateway: ${label}: Gemini doesn't serve ${geminiModel} here (${providers.gemini.errorMessage(text) || `HTTP ${upRes.statusCode}`}); sending ${next} instead`);
          geminiModel = next;
          outBody = geminiBody(geminiModel);
          url = geminiUrl(geminiModel);
          headers = geminiHeaders(geminiAuth, outBody.length);
          continue;
        }
        if (line.kind === 'key' && provider.classify(upRes.statusCode, text) === 'used-up') {
          const detail = providers.gemini.errorMessage(text);
          lastError = detail;
          state.recordKey(item.id, { verdict: 'used-up', status: upRes.statusCode, detail });
          log(`gateway: API key "${label}" unavailable (HTTP ${upRes.statusCode}); trying next key`);
          events.emit('switch', { keyId: item.id, label, status: upRes.statusCode, detail });
          upRes = null;
          break;
        }
        if (line.kind === 'account' && upRes.statusCode === 429 && !quota429 && capacityTries < GEMINI_CAPACITY_TRIES) {
          // Antigravity asks again when Google has no capacity for a model just now; so does
          // this: the same model after a moment, then another model the account offers.
          capacityTries++;
          let other = null;
          if (capacityTries > 1) while (geminiFallbacks.length && (other = geminiFallbacks.shift()) === geminiModel) other = null;
          const why = providers.gemini.errorMessage(text) || 'HTTP 429';
          if (other) {
            log(`gateway: ${label}: Google has no capacity for ${geminiModel} just now (${why}); sending ${other} instead`);
            geminiModel = other;
          } else {
            log(`gateway: ${label}: Google has no capacity for ${geminiModel} just now (${why}); asking again`);
            await new Promise((r) => setTimeout(r, GEMINI_CAPACITY_WAIT_MS()));
          }
          outBody = geminiBody(geminiModel);
          url = geminiUrl(geminiModel);
          headers = geminiHeaders(geminiAuth, outBody.length);
          continue;
        }
        upstream.destroy();
        const detail = providers.gemini.errorMessage(text) || `HTTP ${upRes.statusCode}`;
        if (upRes.statusCode === 429) {
          if (line.kind === 'account' && quota429) {
            state.recordAccount(item.id, { ok: false, reason: `usage limit reached: ${detail}` });
            log(`gateway: ${label} unavailable (HTTP 429: ${detail}); trying the next line`);
            events.emit('switch', { accountId: item.id, label, status: 429, detail });
          } else if (line.kind === 'account') {
            // A per-minute limit or no capacity just now: this account sits out a few seconds.
            const wait = Math.min(60, Math.max(5, Number(upRes.headers['retry-after']) || 10));
            busyUntil.set(item.id, Date.now() + wait * 1000);
            busy = Math.max(busy, wait);
            log(`gateway: ${label}: rate limited for a few seconds (${detail}); trying the next line`);
          } else {
            lastError = detail;
            if (quota429) {
              state.recordKey(item.id, { verdict: 'used-up', status: 429, detail });
              events.emit('switch', { keyId: item.id, label, status: 429, detail });
            }
            log(`gateway: API key "${label}" unavailable (HTTP 429: ${detail}); trying next key`);
          }
          upRes = null;
          break;
        }
        if (line.kind === 'account' && upRes.statusCode === 403) {
          // The account can't use Code Assist (its project or licence): the next line.
          state.recordAccount(item.id, { ok: false, reason: `sign-in refused: ${detail}` });
          log(`gateway: ${label} unavailable (HTTP 403: ${detail}); trying the next line`);
          events.emit('switch', { accountId: item.id, label, status: 403, detail });
          upRes = null;
          break;
        }
        fail(upRes.statusCode, upRes.statusCode === 400 ? 'invalid_request_error' : 'api_error', `${label}: ${detail}`);
        return;
      }
      if (gemini && line.kind === 'account' && upRes.statusCode === 401 && !refreshed) {
        refreshed = true;
        upstream.destroy();
        try {
          creds = await googleAuth.refresh(item.id);
          geminiAuth.token = creds.accessToken;
          headers = geminiHeaders(geminiAuth, outBody.length);
          continue;
        } catch (err) {
          state.recordAccount(item.id, { ok: false, reason: `sign-in refused: ${err.message}` });
          log(`gateway: ${label}: Google sign-in refused and could not be renewed (${err.message}); trying the next line`);
          events.emit('switch', { accountId: item.id, label, status: 401, detail: err.message });
          upRes = null;
          break;
        }
      }
      if (chatgpt && upRes.statusCode === 400 && attempt === 0) {
        // The backend's model list may have changed since it was last asked: ask again,
        // and send the request once more with a model it lists now.
        const text = (await readBody(upRes, MAX_ERROR_BODY).catch(() => Buffer.alloc(0))).toString('utf8');
        if (chatgptModels.isModelRefusal(400, text)) {
          const again = await chatgptModels.pick(model, item.id, creds, cfg, { force: true });
          if (again !== chatgptModel) {
            log(`gateway: ${label}: the ChatGPT backend no longer lists ${chatgptModel}; sending ${again} instead`);
            chatgptModel = again;
            outBody = chatgptBody(chatgptModel);
            headers = chatgptHeaders(creds, outBody.length);
            continue;
          }
        }
        // Not a model problem, or nothing better to send: hand the answer on as it is.
        upstream.destroy();
        fail(400, 'invalid_request_error', `${label}: ${provider.errorMessage(text) || text || 'HTTP 400'}`);
        return;
      }
      if (chatgpt && upRes.statusCode === 401 && !refreshed) {
        refreshed = true;
        upstream.destroy();
        try {
          creds = await openaiAuth.refresh(item.id);
          headers = chatgptHeaders(creds, outBody.length);
          continue;
        } catch (err) {
          state.recordAccount(item.id, { ok: false, reason: `sign-in refused: ${err.message}` });
          log(`gateway: ${label}: sign-in refused and could not be renewed (${err.message}); trying the next line`);
          events.emit('switch', { accountId: item.id, label, status: 401, detail: err.message });
          upRes = null;
        }
      }
      break;
    }
    if (!upRes) continue;

    // ---- what the answer means for the line
    const status = upRes.statusCode;
    const ref = line.kind === 'account' ? { accountId: item.id, label } : { keyId: item.id, label };
    if (line.kind === 'account' && (status === 429 || status === 401 || status === 403)) {
      const errBody = await readBody(upRes, MAX_ERROR_BODY).catch(() => Buffer.alloc(0));
      const text = errBody.toString('utf8');
      const detail = provider.errorMessage(text) || `HTTP ${status}`;
      // A usage limit says so; any other 429 is a passing refusal, so the account isn't set aside for it.
      const limited = status === 429 && (provider.id === 'openai'
        ? providers.openai.isLimit(status, text, upRes.headers)
        : gemini ? providers.gemini.isLimit(status, text)
        : accounts.isLimitReason(detail) || /rejected/i.test(String(upRes.headers['anthropic-ratelimit-unified-status'] || '')));
      // "would exceed your account's rate limit" is a short burst refusal, not the plan
      // running out: that account is only skipped for this request and the next few seconds.
      if (status === 429 && !limited) {
        const wait = Math.min(60, Math.max(5, Number(upRes.headers['retry-after']) || 10));
        busyUntil.set(item.id, Date.now() + wait * 1000);
        busy = Math.max(busy, wait);
      }
      if (status !== 429 || limited) {
        state.recordAccount(item.id, { ok: false, reason: limited ? `usage limit reached: ${detail}` : `sign-in refused: ${detail}` });
      }
      if (chatgpt) recordChatgptUsage(item, upRes.headers);
      log(`gateway: ${label} unavailable (HTTP ${status}: ${detail}); trying the next line`);
      events.emit('switch', { ...ref, status, detail });
      continue;
    }
    if (line.kind === 'key' && status >= 400) {
      const errBody = await readBody(upRes, MAX_ERROR_BODY).catch(() => Buffer.alloc(0));
      const text = errBody.toString('utf8');
      if (provider.classify(status, text) === 'used-up') {
        const detail = provider.errorMessage(text);
        lastError = detail;
        state.recordKey(item.id, { verdict: 'used-up', status, detail });
        log(`gateway: API key "${label}" unavailable (HTTP ${status}); trying next key`);
        events.emit('switch', { ...ref, status, detail });
        continue;
      }
      events.emit('request', { ...ref, status, path: req.url });
      if (res.destroyed || res.headersSent) return;
      // The error in the client's format, with the provider's message.
      if (inbound === wire) {
        res.writeHead(status, responseHeaders(upRes.headers, errBody.length));
        res.end(errBody);
      } else {
        sendError(res, status, status === 400 ? 'invalid_request_error' : status === 429 ? 'rate_limit_error' : 'api_error', provider.errorMessage(text) || `HTTP ${status} from ${provider.name}`, inbound);
      }
      return;
    }
    if (status >= 400) {
      // An account's other refusals (a malformed request, say) are the client's to see.
      const errBody = await readBody(upRes, MAX_ERROR_BODY).catch(() => Buffer.alloc(0));
      events.emit('request', { ...ref, status, path: req.url });
      if (res.destroyed || res.headersSent) return;
      if (inbound === wire) {
        res.writeHead(status, responseHeaders(upRes.headers, errBody.length));
        res.end(errBody);
      } else {
        sendError(res, status, status === 400 ? 'invalid_request_error' : 'api_error', provider.errorMessage(errBody.toString('utf8')) || `HTTP ${status} from ${provider.name}`, inbound);
      }
      return;
    }

    // ---- it answered
    if (line.kind === 'account') {
      if (state.load().accounts[item.id]?.ok === false) state.recordAccount(item.id, { ok: true, reason: '' });
      ctx.noteAccountInUse(item, { desktop });
      if (chatgpt) recordChatgptUsage(item, upRes.headers);
    } else {
      ctx.noteKeyInUse(item, { desktop });
    }
    events.emit('request', { ...ref, status, path: req.url });
    const sentModel = gemini ? geminiModel : chatgpt ? chatgptModel : model;
    log(`gateway: ${inbound} request went out on ${line.kind === 'key' ? `API key "${label}"` : label}${sentModel !== requested ? ` as ${sentModel}` : ''} (HTTP ${status})`);
    deliver(res, upRes, upstream, { inbound, wire, clientStream, upstreamStream, model: requested || model, includeUsage: Boolean(parsed.includeUsage), toolKinds });
    return;
  }

  if (busy) {
    // Only a passing rate limit stood in the way: answer like the service does, so the client
    // waits and retries by itself instead of stopping on a billing error.
    log(`gateway: every line is busy or out; accounts rate limited for ${busy}s, asking the client to retry`);
    if (!res.destroyed && !res.headersSent) {
      res.setHeader('retry-after', String(busy));
      sendError(res, 429, 'rate_limit_error', `claude-nonstop: your accounts are rate limited for a few seconds; retrying in ${busy}s.`, inbound);
    }
    return;
  }
  events.emit('exhausted', {});
  const reason = desktop
    ? 'no subscription account has usage left and no API key has credit right now. Add an account or top up a key in the web UI, or sign in to Claude.ai in the desktop app.'
    : named
      ? `${named.length ? `${named[0].item.label} has no usage left right now` : 'that account is gone or paused'}.`
      : !lines.length
      ? 'no API key matched this session.'
      : !attempted
        ? `every API key is used up (${cooled} cooling down).`
        : 'every API key is used up for this request.';
  log(`gateway: request exhausted every line; attempted=${attempted}, coolingDown=${cooled}`);
  fail(402, 'billing_error', `claude-nonstop: ${reason}` + (lastError ? ` Last upstream error: ${lastError}` : ''));
}

// Codex's rate-limit headers come with every answer from the Codex backend; they're this
// account's usage readout.
const usageWritten = new Map(); // account id -> { key, at }
function recordChatgptUsage(account, headers) {
  const u = providers.openai.usageFromHeaders(headers);
  if (!u) return;
  // Written when it changes, or once a minute: not on every answer.
  const key = JSON.stringify(u);
  const last = usageWritten.get(account.id);
  if (last && last.key === key && Date.now() - last.at < 60000) return;
  usageWritten.set(account.id, { key, at: Date.now() });
  state.recordUsage(account.id, { ...u, at: Date.now() });
  events.notify('usage', { id: account.id });
}

// A request on a path the gateway doesn't translate, sent as it came on the first Anthropic
// line (an account for the desktop app, a key for everyone).
async function rawAnthropic(req, res, ctx, body, desktop) {
  const { cfg, vault } = ctx.current();
  const lines = [];
  if (desktop) {
    for (const group of relay.groups(cfg, vault.keys)) {
      if (group.kind === 'account') lines.push({ kind: 'account', item: group.account });
      else for (const key of group.keys) lines.push({ kind: 'key', item: key });
    }
  } else {
    for (const key of keysFor(req, cfg, vault.keys)) lines.push({ kind: 'key', item: key });
  }
  for (const line of lines.filter((l) => providers.of(l.item).id === 'anthropic')) {
    const { item } = line;
    let outBody;
    let headers;
    if (line.kind === 'account') {
      const { token } = await claudeToken(item, cfg);
      if (!token) continue;
      outBody = asClaudeCodeBody(body);
      headers = claudeAccountHeaders(req.headers, true, token, outBody.length);
    } else {
      if (state.isCoolingDown(item.id, cfg.cooldownMinutes)) continue;
      outBody = asPlainApiBody(body);
      headers = claudeKeyHeaders(req.headers, true, item.key, outBody.length);
    }
    const { res: upRes, upstream, error } = await forward(`${cfg.upstream}${req.url}`, req.method, outBody, headers);
    if (error) {
      log(`gateway: ${item.label}: couldn't reach ${cfg.upstream} (${error.message}); trying the next line`);
      continue;
    }
    if (upRes.statusCode === 401 || upRes.statusCode === 403 || (upRes.statusCode === 429 && line.kind === 'account')) {
      upstream.destroy();
      continue;
    }
    log(`gateway: ${req.method} ${req.url.split('?')[0]} went out on ${item.label} (HTTP ${upRes.statusCode})`);
    pipe(res, upRes, upstream);
    return;
  }
  if (!res.destroyed && !res.headersSent) sendError(res, 402, 'billing_error', 'claude-nonstop: no Anthropic line could take this request.');
}

module.exports = { handle, claudeToken, renewExpiring, sameToken, sendError, readBody, isAccountToken, asPlainApiBody, asClaudeCodeBody, asSignInBody, clientOf, modelFor, KEYS_HEADER, LINE_HEADER };
