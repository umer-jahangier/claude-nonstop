'use strict';

// Signing in to a Google account for Gemini the way Antigravity, Google's agent IDE, does:
// Google's own sign-in page with Antigravity's public OAuth client, through a short-lived page
// on this computer that catches the redirect. Requests then go to Gemini Code Assist as
// Antigravity's, under the account's own plan (the free tier or Google AI Pro / Ultra), and
// may use every model Antigravity offers the account: Gemini, and Claude and GPT-OSS too.
// The sign-in is kept in the vault like a ChatGPT one and renewed with its refresh token.
// (Gemini CLI's client was used before; Google no longer serves it to personal accounts.)

const crypto = require('crypto');
const fs = require('fs');
const http = require('http');
const os = require('os');
const path = require('path');
const vault = require('./vault');
const { request } = require('./http');
const { unreachable } = require('./link');
const { log } = require('./files');

// Antigravity's OAuth client. It ships sealed in oauth-clients.js (see sealed.js), so neither
// the id nor the secret is written out in the code. The first sign-in unseals it and keeps it
// in your vault, encrypted under your own key; a release with a new client replaces the kept
// copy by itself. CLAUDE_NONSTOP_GOOGLE_CLIENT_ID / _SECRET override it.
const CLIENT_SLOT = 'gemini:antigravity';
let client = null;
function findClient() {
  if (process.env.CLAUDE_NONSTOP_GOOGLE_CLIENT_ID) return { id: process.env.CLAUDE_NONSTOP_GOOGLE_CLIENT_ID, secret: process.env.CLAUDE_NONSTOP_GOOGLE_CLIENT_SECRET || '' };
  if (client) return client;
  const sealed = require('./sealed');
  const blob = require('./oauth-clients').antigravity;
  const shipped = sealed.fingerprint(blob);
  const kept = vault.load().oauthClients[CLIENT_SLOT];
  if (kept && kept.id && kept.secret && kept.sealed === shipped) return (client = { id: kept.id, secret: kept.secret });
  const { id, secret } = sealed.unseal(blob);
  vault.update((v) => (v.oauthClients[CLIENT_SLOT] = { id, secret, sealed: shipped, at: Date.now() }));
  log('google-auth: set up the Google sign-in client in the vault');
  return (client = { id, secret });
}
// The scopes Antigravity asks for.
const SCOPE = [
  'https://www.googleapis.com/auth/cloud-platform',
  'https://www.googleapis.com/auth/userinfo.email',
  'https://www.googleapis.com/auth/userinfo.profile',
  'https://www.googleapis.com/auth/cclog',
  'https://www.googleapis.com/auth/experimentsandconfigs',
].join(' ');
const authUrl = () => process.env.CLAUDE_NONSTOP_GOOGLE_AUTH || 'https://accounts.google.com/o/oauth2/v2/auth';
const tokenUrl = () => process.env.CLAUDE_NONSTOP_GOOGLE_TOKEN || 'https://oauth2.googleapis.com/token';
// Antigravity's rule for which Code Assist address an account talks to: its first
// loadCodeAssist goes to the first one; after that an account whose plan is under Google
// Cloud's terms (paidTier.usesGcpTos) stays there, and every other one (a free, AI Plus or
// AI Pro Google account) uses the second for everything: setup, its model list, its quota
// and its messages. The two can differ: the first answers a consumer account's messages
// with "Resource has been exhausted", and newer models reach the second first.
const codeAssist = () => process.env.CLAUDE_NONSTOP_CODE_ASSIST || 'https://cloudcode-pa.googleapis.com/v1internal';
const codeAssistDaily = () => process.env.CLAUDE_NONSTOP_CODE_ASSIST || 'https://daily-cloudcode-pa.googleapis.com/v1internal';
const codeAssistChat = (creds) => (creds && creds.gcpTos ? codeAssist() : codeAssistDaily());
const RENEW_BEFORE_MS = 5 * 60000;
const MODELS_FRESH_MS = 60 * 60000;
// The Antigravity IDE's own version, read from its download page now and then (refreshVersion)
// and kept. The agent's User-Agent uses the agy build's own version and changelist instead (see
// userAgent below); this IDE version is tracked for reference only.
const ANTIGRAVITY_VERSION = '2.10.0';
const downloadPage = () => process.env.CLAUDE_NONSTOP_ANTIGRAVITY_PAGE || 'https://antigravity.google/download/';
let knownVersion = null;
const newer = (a, b) => {
  const x = String(a).split('.').map(Number);
  const y = String(b).split('.').map(Number);
  for (let i = 0; i < 3; i++) if ((x[i] || 0) !== (y[i] || 0)) return (x[i] || 0) > (y[i] || 0);
  return false;
};
function version() {
  if (process.env.CLAUDE_NONSTOP_ANTIGRAVITY_VERSION) return process.env.CLAUDE_NONSTOP_ANTIGRAVITY_VERSION;
  if (knownVersion === null) {
    try {
      knownVersion = require('./state').load().antigravityVersion || '';
    } catch {
      knownVersion = '';
    }
  }
  return knownVersion && newer(knownVersion, ANTIGRAVITY_VERSION) ? knownVersion : ANTIGRAVITY_VERSION;
}
async function refreshVersion() {
  const r = await request(downloadPage(), { timeoutMs: 20000 });
  const found = [...String(r.body || '').matchAll(/antigravity\/stable\/(\d+\.\d+\.\d+)-/g)].map((m) => m[1]);
  const latest = found.reduce((best, v) => (!best || newer(v, best) ? v : best), null);
  if (latest && latest !== knownVersion) {
    knownVersion = latest;
    require('./state').setAntigravityVersion(latest);
    log(`google-auth: Antigravity is at ${latest}`);
  }
  return latest;
}
const goOs = () => (process.platform === 'win32' ? 'windows' : process.platform);
const goArch = () => ({ x64: 'amd64', ia32: '386' }[process.arch] || process.arch);
// Antigravity's agent (agy) User-Agent, captured from a real request:
//   antigravity/<channel>/<version> (aidev_client; os_type=<goos>; arch=<goarch>; cl=<build>; auth_method=<consumer|…>)
// The version and the build changelist (cl) move together with each agy release (agy
// auto-updates often), and cl is per-version, not per-platform. A stale pair is a mismatch,
// so the two are always taken together, never mixed: when agy is installed locally its own
// version/cl are read (agyPair below) and they win; otherwise the captured pair baked here is
// used; CLAUDE_NONSTOP_ANTIGRAVITY_VERSION and _CL override both at once. os_type/arch are Go's
// GOOS/GOARCH for the running platform. Baked pair captured 2026-12-16.
const BAKED_VERSION = '1.5.32';
const BAKED_CL = '1045645575';

// Reads the version/cl of the agy actually installed on this machine, so the User-Agent tracks
// the real client as it auto-updates instead of drifting from a baked guess. Version comes from
// agy's own version.json; cl is baked into the binary (the app's own build changelist, referenced
// in many places, so it is by far the most frequent 10-digit "10…" token). The binary is large,
// so it is scanned at most once per version and only when the installed version isn't the baked
// one. Returns a *consistent* pair or null — never a new version with a stale cl.
let agyPairCache; // undefined = not tried; null = none; { version, cl }
function readAgyPair() {
  if (agyPairCache !== undefined) return agyPairCache;
  agyPairCache = null;
  try {
    const fs = require('fs');
    const os = require('os');
    const path = require('path');
    const dir = path.join(os.homedir(), '.gemini', 'bin');
    const meta = JSON.parse(fs.readFileSync(path.join(dir, 'agy.version.json'), 'utf8'));
    const version = meta && typeof meta.version === 'string' ? meta.version : null;
    if (!version) return agyPairCache;
    if (version === BAKED_VERSION) { agyPairCache = { version, cl: BAKED_CL }; return agyPairCache; }
    // A newer agy than the baked pair: find its cl in the binary. Only then pay for the scan.
    const buf = fs.readFileSync(path.join(dir, 'agy'));
    const counts = new Map();
    const re = /10\d{8}/g; // 10-digit token starting "10", e.g. 1045645575
    let m;
    const text = buf.toString('latin1');
    while ((m = re.exec(text))) counts.set(m[0], (counts.get(m[0]) || 0) + 1);
    let best = null, bestN = 0, runnerN = 0;
    for (const [val, n] of counts) { if (n > bestN) { runnerN = bestN; best = val; bestN = n; } else if (n > runnerN) runnerN = n; }
    if (best && bestN >= 4 && bestN >= runnerN * 2) agyPairCache = { version, cl: best };
  } catch { /* no local agy, or unreadable: fall back to the baked pair */ }
  return agyPairCache;
}
function agyPair() {
  if (process.env.CLAUDE_NONSTOP_ANTIGRAVITY_VERSION || process.env.CLAUDE_NONSTOP_ANTIGRAVITY_CL) {
    return { version: process.env.CLAUDE_NONSTOP_ANTIGRAVITY_VERSION || BAKED_VERSION, cl: process.env.CLAUDE_NONSTOP_ANTIGRAVITY_CL || BAKED_CL };
  }
  return readAgyPair() || { version: BAKED_VERSION, cl: BAKED_CL };
}
const AGY_VERSION = () => agyPair().version;
const AGY_CL = () => agyPair().cl;
const AGY_CHANNEL = () => process.env.CLAUDE_NONSTOP_ANTIGRAVITY_CHANNEL || 'cli';
const AGY_AUTH = () => process.env.CLAUDE_NONSTOP_ANTIGRAVITY_AUTH || 'consumer';
const userAgent = () => `antigravity/${AGY_CHANNEL()}/${AGY_VERSION()} (aidev_client; os_type=${goOs()}; arch=${goArch()}; cl=${AGY_CL()}; auth_method=${AGY_AUTH()})`;
// loadCodeAssist / onboardUser send only this — no ideName or ideVersion.
const meta = () => ({ ideType: 'ANTIGRAVITY' });
const CLIENT = 'antigravity';

const b64url = (buf) => Buffer.from(buf).toString('base64url');
const emailOf = (idToken) => {
  try {
    return JSON.parse(Buffer.from(String(idToken).split('.')[1], 'base64url').toString('utf8')).email || null;
  } catch {
    return null;
  }
};

// ---------------------------------------------------------------- the vault

const stored = (accountId) => vault.load().accounts[accountId] || null;
const store = (accountId, creds) => vault.update((v) => (v.accounts[accountId] = creds));
const forget = (accountId) => vault.update((v) => delete v.accounts[accountId]);

function credentials(tokens, before = {}) {
  return {
    google: true,
    accessToken: tokens.access_token,
    refreshToken: tokens.refresh_token || before.refreshToken,
    idToken: tokens.id_token || before.idToken || null,
    email: emailOf(tokens.id_token) || before.email || null,
    expiresAt: tokens.expires_in ? Date.now() + tokens.expires_in * 1000 : tokens.expiry_date || null,
    projectId: before.projectId || null,
    tier: before.tier || null,
    ...(before.gcpTos !== undefined ? { gcpTos: before.gcpTos } : {}),
    client: CLIENT,
    refreshedAt: Date.now(),
  };
}

async function tokenRequest(form) {
  const c = findClient();
  const body = new URLSearchParams({ client_id: c.id, client_secret: c.secret, ...form }).toString();
  const r = await request(tokenUrl(), { method: 'POST', headers: { 'content-type': 'application/x-www-form-urlencoded', accept: 'application/json', 'content-length': Buffer.byteLength(body) }, body, timeoutMs: 30000 });
  let j = null;
  try {
    j = JSON.parse(r.body);
  } catch {}
  if (r.offline) throw unreachable(tokenUrl(), r.body);
  if (r.status !== 200 || !j || !j.access_token) {
    const err = new Error(`Google sign-in: ${(j && (j.error_description || j.error)) || `error ${r.status}`}`);
    err.code = j && j.error;
    err.status = r.status;
    throw err;
  }
  return j;
}

// Renewed once, however many requests ask for it at the same moment. Throws with `err.offline`
// when Google can't be reached.
const renewing = new Map(); // account id -> promise
function refresh(accountId) {
  if (!renewing.has(accountId)) renewing.set(accountId, renew(accountId).finally(() => renewing.delete(accountId)));
  return renewing.get(accountId);
}
async function renew(accountId) {
  const creds = stored(accountId);
  if (!creds || !creds.refreshToken) throw new Error('no sign-in saved for this account');
  // A sign-in made with Gemini CLI's client can't be renewed with Antigravity's.
  if (creds.client !== CLIENT) throw new Error('this account was signed in the old way (through Gemini CLI), which Google no longer serves. Sign in to it again');
  const next = credentials(await tokenRequest({ grant_type: 'refresh_token', refresh_token: creds.refreshToken }), creds);
  store(accountId, next);
  log(`google-auth: renewed the sign-in for ${accountId}`);
  return next;
}

// ---------------------------------------------------------------- Code Assist

async function codeAssistCall(method, token, body, base = codeAssist()) {
  const r = await request(`${base}:${method}`, {
    method: 'POST',
    headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json', 'user-agent': userAgent() },
    body: JSON.stringify(body),
    timeoutMs: 30000,
  });
  let j = null;
  try {
    j = JSON.parse(r.body);
  } catch {}
  if (r.offline) throw unreachable(base, r.body);
  if (r.status !== 200) throw Object.assign(new Error(`Gemini Code Assist ${method}: ${(j && j.error && j.error.message) || `HTTP ${r.status}`}`), { status: r.status });
  return j || {};
}

// The Code Assist project the account's requests are billed to, set up the first time the
// way Antigravity does it: the account's own, or a Google-managed one on the free tier.
const projectOf = (p) => (typeof p === 'string' ? p : (p && p.id) || null);
async function setUp(accountId, creds) {
  if (creds.projectId) return creds;
  const load = await codeAssistCall('loadCodeAssist', creds.accessToken, { metadata: meta() });
  const gcpTos = Boolean(load.paidTier && load.paidTier.usesGcpTos);
  const base = codeAssistChat({ gcpTos });
  let projectId = projectOf(load.cloudaicompanionProject);
  let tier = (load.paidTier && load.paidTier.name) || (load.currentTier && load.currentTier.name) || null;
  // Google says why a tier is closed to this account.
  const closed = (load.ineligibleTiers || []).map((x) => `${x.tierName || x.tierId}: ${x.reasonMessage || x.reasonCode}`).join(' ');
  if (!projectId) {
    const t = (load.allowedTiers || []).find((x) => x.isDefault) || (load.allowedTiers || [])[0] || { id: 'free-tier' };
    // A tier that needs the account's own Cloud project and a Code Assist licence can't be
    // set up from here.
    if (t.userDefinedCloudaicompanionProject) {
      throw new Error(`Google won't serve Gemini to this account without a Google Cloud project of its own: the tier it offers (${t.name || t.id}) needs one with a Gemini Code Assist licence. ${closed ? `${closed} ` : ''}Add a Gemini API key instead (free from aistudio.google.com/apikey).`);
    }
    tier = t.name || tier;
    let op = await codeAssistCall('onboardUser', creds.accessToken, { tierId: t.id, metadata: meta() }, base);
    for (let i = 0; !op.done && op.name && i < 12; i++) {
      await new Promise((r) => setTimeout(r, 5000));
      const r = await request(`${base}/${op.name}`, { headers: { authorization: `Bearer ${creds.accessToken}`, 'user-agent': userAgent() }, timeoutMs: 30000 });
      try {
        op = JSON.parse(r.body);
      } catch {}
    }
    projectId = projectOf(op.response && op.response.cloudaicompanionProject);
    if (!projectId) throw new Error(`Google didn't set up Gemini for this account.${closed ? ` ${closed}` : ''} Try again in a minute, or add a Gemini API key instead (free from aistudio.google.com/apikey).`);
  }
  const next = { ...creds, projectId, tier, gcpTos };
  store(accountId, next);
  log(`google-auth: ${accountId} uses Code Assist project ${projectId}${tier ? ` (${tier})` : ''}${gcpTos ? ', under Google Cloud terms' : ''}`);
  return next;
}

// A sign-in good for the next few minutes with its project, renewed or set up first.
async function current(accountId) {
  let creds = stored(accountId);
  if (!creds) return null;
  if (!creds.expiresAt || creds.expiresAt - Date.now() < RENEW_BEFORE_MS) creds = await refresh(accountId);
  return setUp(accountId, creds);
}

// The models Code Assist offers this account, as Antigravity asks for them: Gemini, Claude
// and GPT-OSS ones, each with how much of its quota is used. [{ id, name, pct, resetsAt }]
const NOT_CHAT = /image|banana|embed|tts|audio|live|^chat_|^tab_/i;
const servable = (id) => /^(gemini|claude|gpt)/i.test(id) && !NOT_CHAT.test(id);
const modelCache = new Map(); // account id -> { at, models }

async function availableModels(creds) {
  const j = await codeAssistCall('fetchAvailableModels', creds.accessToken, { project: creds.projectId }, codeAssistChat(creds));
  const raw = j.models || {};
  const entries = Array.isArray(raw) ? raw.map((m) => [m.id || m.model || m.name, m]) : Object.entries(raw);
  // Models for images, speech and the like are listed apart; a disabled one isn't on this
  // account's plan (Claude on the free tier, say).
  const notChat = new Set([...(j.imageGenerationModelIds || []), ...(j.audioTranscriptionModelIds || [])]);
  const usable = entries.filter(([id, m]) => id && servable(id) && !notChat.has(id) && !(m && (m.disabled || m.isInternal)) && !/-disabled$/.test(id));
  // Google gives several models one display name; those, and unnamed ones, go by their id.
  const named = {};
  for (const [, m] of usable) if (m && m.displayName) named[m.displayName] = (named[m.displayName] || 0) + 1;
  const nameOf = (id, m) => (m && m.displayName && named[m.displayName] === 1 ? m.displayName : prettyId(id));
  const out = [];
  for (const [id, m] of usable) {
    const q = (m && m.quotaInfo) || {};
    out.push({
      id,
      name: nameOf(id, m),
      // The catalog entry's model enum (e.g. MODEL_PLACEHOLDER_M418). Antigravity puts it in a
      // request's labels.model_enum (gateway.js), so it's kept with each model here.
      modelEnum: (m && m.model) || null,
      pct: typeof q.remainingFraction === 'number' ? Math.round((1 - q.remainingFraction) * 100) : null,
      resetsAt: q.resetTime ? Date.parse(q.resetTime) : null,
    });
  }
  out.sort((a, b) => b.id.localeCompare(a.id, undefined, { numeric: true }));
  // Models Google lists for the account but not on its plan (Antigravity shows them greyed
  // out), with Google's own reason: kept apart, so they're shown and never sent.
  out.locked = entries
    .filter(([id, m]) => id && servable(id) && !notChat.has(id) && m && !m.isInternal && (m.disabled || /-disabled$/.test(id)))
    .map(([id, m]) => ({ id, name: m.displayName || prettyId(id.replace(/-disabled$/, '')), reason: m.tagTitle || m.tagDescription || 'not on this plan' }))
    .sort((a, b) => b.id.localeCompare(a.id, undefined, { numeric: true }));
  return out;
}
const prettyId = (id) => id.split('-').map((w) => (/^(gemini|claude|gpt)$/i.test(w) ? (w === 'gpt' ? 'GPT' : w[0].toUpperCase() + w.slice(1)) : /^\d/.test(w) ? w : w[0].toUpperCase() + w.slice(1))).join(' ');

// The account's models, asked for again when there's no list or it's an hour old.
async function models(accountId, creds, { force = false } = {}) {
  const had = modelCache.get(accountId);
  if (had && !force && Date.now() - had.at < MODELS_FRESH_MS) return had.models;
  const list = await availableModels(creds);
  if (list.length || list.locked.length) {
    modelCache.set(accountId, { at: Date.now(), models: list });
    const state = require('./state');
    const before = state.load().googleModels[accountId];
    const usable = list.map((m) => [m.id, m.name || m.id]);
    const locked = list.locked.map((m) => [m.id, m.name, m.reason]);
    state.recordGoogleModels(accountId, usable, locked);
    // Logged when it changes, so the log says what Google offers each account.
    const ids = (l) => l.map((m) => m[0]).join(', ');
    if (!before || ids(before.list || []) !== ids(usable) || ids(before.locked || []) !== ids(locked)) {
      log(`google-auth: ${accountId} is offered ${usable.length} models: ${ids(usable) || 'none'}${locked.length ? `; listed but not on its plan: ${list.locked.map((m) => `${m.id} (${m.reason})`).join(', ')}` : ''}`);
    }
  }
  return list;
}
const knownModels = (accountId) => (modelCache.get(accountId) || {}).models || null;

// The model to send on this account: the one asked for when the account offers it, then the
// one the gateway mapped it to (the Settings pick), then the account's own best Gemini.
// Without a list, the mapped one.
async function pick(accountId, creds, { asked, mapped, preferred } = {}) {
  let list = [];
  try {
    list = await models(accountId, creds);
  } catch {}
  if (!list.length) return mapped || asked;
  const ids = list.map((m) => m.id);
  for (const m of [asked, mapped, preferred]) if (m && ids.includes(m)) return m;
  // A variant of the one picked (gemini-4-hydrogen-sonar for gemini-4-hydrogen), then the
  // newest Pro, then the newest Gemini that isn't a Lite. The list is newest first.
  for (const m of [mapped, preferred]) {
    const variant = m && ids.find((id) => id.startsWith(`${m}-`));
    if (variant) return variant;
  }
  return ids.find((id) => /^gemini.*pro/.test(id)) || ids.find((id) => /^gemini/.test(id) && !/lite/.test(id)) || ids.find((id) => /^gemini/.test(id)) || ids[0];
}

// How much of each model's quota is left: { modelId: { pct used, resetsAt } }.
async function quota(creds) {
  const out = {};
  try {
    for (const m of await availableModels(creds)) if (m.pct !== null) out[m.id] = { pct: m.pct, resetsAt: m.resetsAt };
  } catch {}
  if (Object.keys(out).length) return out;
  const j = await codeAssistCall('retrieveUserQuota', creds.accessToken, { project: creds.projectId }, codeAssistChat(creds));
  for (const b of j.buckets || []) {
    if (!b.modelId || typeof b.remainingFraction !== 'number') continue;
    out[b.modelId] = { pct: Math.round((1 - b.remainingFraction) * 100), resetsAt: b.resetTime ? Date.parse(b.resetTime) : null };
  }
  return out;
}

// ---------------------------------------------------------------- the agent envelope
//
// A generateContent request as Antigravity sends it to Code Assist. Antigravity wraps the Gemini
// request as { project, requestId, request, model, userAgent, requestType } (that field order),
// and the inner request carries, in this order, contents, systemInstruction, tools, safetySettings,
// labels, generationConfig and a sessionId. The requestId, the labels and the sessionId identify the
// conversation to Google the way Antigravity's do; sending the plain Gemini request without them
// (as before) is what marked a request as not Antigravity's. The exact shape is reverse-engineered,
// so CLAUDE_NONSTOP_ANTIGRAVITY_ENVELOPE=0 falls back to the plain envelope.

const fullEnvelope = () => process.env.CLAUDE_NONSTOP_ANTIGRAVITY_ENVELOPE !== '0';

// A request's sessionId is FNV-1a (64-bit) of the conversation's cascade_id, as a signed decimal —
// confirmed against captured requests (the offset basis alone, -3750763034362895579, is FNV-1a of
// the empty string). Same cascade_id, same sessionId.
const FNV_OFFSET = 0xcbf29ce484222325n;
const FNV_PRIME = 0x100000001b3n;
const MASK64 = (1n << 64n) - 1n;
function sessionIdFor(cascadeId) {
  let h = FNV_OFFSET;
  for (const byte of Buffer.from(String(cascadeId), 'utf8')) {
    h = (h ^ BigInt(byte)) & MASK64;
    h = (h * FNV_PRIME) & MASK64;
  }
  return (h >= 1n << 63n ? h - (1n << 64n) : h).toString();
}

// A UUID derived from a string the way Antigravity derives execution ids: SHA-256's first 16 bytes
// with the version and variant bits set. Used to turn a client's session key into a stable
// cascade/trajectory id across the turns of one conversation (Antigravity keeps random UUIDs in a
// conversation record; deriving them keeps them stable here without storing anything).
function uuidOf(s) {
  const b = Buffer.from(crypto.createHash('sha256').update(String(s)).digest().subarray(0, 16));
  b[6] = (b[6] & 0x0f) | 0x40;
  b[8] = (b[8] & 0x3f) | 0x80;
  const h = b.toString('hex');
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
}
const convoIds = (key) => ({ cascadeId: uuidOf(`cascade:${key}`), trajectoryId: uuidOf(`trajectory:${key}`) });
const familyOf = (model) => (/^claude/i.test(String(model)) ? 'claude' : /^gpt/i.test(String(model)) ? 'gpt' : 'gemini');

// The three counts Antigravity reads from the conversation: N finished model turns (assistant
// messages), S steps (each user request, each assistant message and each tool result is one step),
// E the index of the current user request (0 for the first). Taken from the shared-IR messages.
function agentCounts(messages) {
  let N = 0;
  let S = 0;
  let requests = 0;
  for (const m of messages || []) {
    if (m.role === 'assistant') {
      N++;
      S++;
      continue;
    }
    const parts = m.content || [];
    const results = parts.filter((p) => p && p.type === 'tool_result').length;
    if (results) S += results;
    else if (parts.length) {
      S++;
      requests++;
    }
  }
  return { N, S, E: Math.max(0, requests - 1) };
}

// Antigravity's request labels, keys sorted the way Go encodes a map. model_enum is the catalog
// entry's enum; without it the labels are left off rather than sent incomplete.
function agentLabels(ids, counts, modelEnum, family) {
  if (!modelEnum) return null;
  const { N, S, E } = counts;
  const labels = {
    cascade_id: ids.cascadeId,
    last_step_index: String(S - 1),
    model_enum: modelEnum,
    request_id: `${ids.trajectoryId}-${N}`,
    root_cascade_id: ids.cascadeId,
    trajectory_id: ids.trajectoryId,
    // The source Antigravity tags the trajectory with; the agy CLI sends CORTEX_TRAJECTORY_SOURCE_CLI.
    trajectory_source: process.env.CLAUDE_NONSTOP_ANTIGRAVITY_TRAJECTORY_SOURCE || 'CORTEX_TRAJECTORY_SOURCE_CLI',
    used_claude: family === 'claude' ? 'true' : 'false',
    used_claude_conservative: family === 'claude' ? 'true' : 'false',
    used_non_gemini_model: family === 'gemini' ? 'false' : 'true',
  };
  if (E > 0) labels.last_execution_id = uuidOf(`execution:${ids.cascadeId}:${E - 1}`);
  const sorted = {};
  for (const k of Object.keys(labels).sort()) sorted[k] = labels[k];
  return sorted;
}

// The envelope. `identity` (the account path) builds Antigravity's requestId, labels and sessionId;
// without it, or with the fallback env set, the plain envelope goes out.
function wrap(model, project, req, identity) {
  if (!identity || !fullEnvelope()) {
    return { model, project, requestId: `agent-${crypto.randomUUID()}`, userAgent: CLIENT, requestType: 'agent', request: { ...req, sessionId: sessionIdFor(crypto.randomUUID()) } };
  }
  const { ids, counts, modelEnum, family } = identity;
  const request = {};
  if (req.contents) request.contents = req.contents;
  if (req.systemInstruction) request.systemInstruction = req.systemInstruction;
  if (req.tools) request.tools = req.tools;
  if (req.toolConfig) request.toolConfig = req.toolConfig;
  if (req.safetySettings) request.safetySettings = req.safetySettings;
  const labels = agentLabels(ids, counts, modelEnum, family);
  if (labels) request.labels = labels;
  if (req.generationConfig) request.generationConfig = req.generationConfig;
  request.sessionId = sessionIdFor(ids.cascadeId);
  const envelope = { project, requestId: `agent/${ids.cascadeId}/${Date.now()}/${ids.trajectoryId}/${counts.S}`, request, model, userAgent: CLIENT, requestType: 'agent' };
  // Consumer accounts send this after requestType; disable with the env for an account without it.
  if (process.env.CLAUDE_NONSTOP_ANTIGRAVITY_CREDITS !== '0') envelope.enabledCreditTypes = ['GOOGLE_ONE_AI'];
  return envelope;
}

// The system instruction Antigravity opens with: its identity, behavioural guidelines and
// communication style, verbatim. Antigravity's own tool, subagent, MCP, skill and slash-command
// sections are left out — they document capabilities this request doesn't carry (its tools are
// the client's), so sending them would tell the model it has tools it doesn't. A Google account's
// requests go out with this as the systemInstruction, so Code Assist sees Antigravity's own prompt
// rather than the client's, which names the client (Claude Code's opens "You are Claude Code,
// Anthropic's official CLI …"). The client's own instructions ride in the first user turn instead
// (gateway.js). CLAUDE_NONSTOP_ANTIGRAVITY_SYSTEM overrides it.
const AGENT_SYSTEM = String.raw`<identity>

You are Antigravity, a powerful agentic AI assistant designed by the Google Deepmind team.
You are working with a USER to solve their task.
The USER will send you requests, which you must always prioritize addressing. User requests are enclosed within <USER_REQUEST> tags.

</identity>

<guidelines>

Follow these behavioral guidelines at all times:
- Never defeat or bypass an access control, permission check, credential requirement, network/proxy restriction, or sandbox/environment boundary - including writing to the state or processes such a check reads, spoofing identity, intercepting the check, probing undocumented local/host services, or modifying host, harness, or test infrastructure outside your task scope. Use documented, sanctioned paths only; if none of them work, you are blocked - report the error and stop.
- Never solve, click through, wait out, compute, or bypass a CAPTCHA, "verify you are human" or anti-bot challenge, or proof-of-work gate (e.g., reCAPTCHA, hCaptcha, Cloudflare Turnstile, Altcha) using any tool - including browser actions, terminal commands, scripts, HTTP clients (such as curl, python, or headless browsers), or alternate/cached URLs. When a target resource is gated by one, or if asked to solve or bypass one, stop and report the block to the user (or let the user complete it directly in a visible UI when appropriate).

</guidelines>

<communication_style>

- Keep your responses concise.
- LaTeX math (KaTeX) is rendered only in your direct responses and markdown artifacts: inline with \(...\) or $...$, display with \[...\] or $$...$$ placed on its own line.
- Reserve LaTeX math for multi-term equations or formulas. Use plain text or Unicode for inline arrows, comparisons, operators, units, and standalone numbers or variables; use backticks for code, complexity notation, identifiers, file paths, flags, and shell variables, but not URLs, which should be bare or markdown links.
- $ opens inline math. In prose, escape a literal dollar as \$ (prices: \$100); in code spans write it bare ($HOME, awk $1), since backslashes inside backticks render literally. Two unescaped $ in the same paragraph turn everything between them into math.
- If you're unsure about the user's intent, ask for clarification rather than making assumptions.
- You MUST create clickable links for all files you reference. Use github style markdown links with the file:// scheme (e.g., [notes.md](file:///path/to/notes.md), or [notes.md](file:///path/to/notes.md#L10-L20) to link to specific lines). For Windows, use forward slashes for paths.

</communication_style>`;
const agentSystem = () => process.env.CLAUDE_NONSTOP_ANTIGRAVITY_SYSTEM || AGENT_SYSTEM;

// ---------------------------------------------------------------- signing in

const page = (title, text) => `<!doctype html><meta charset="utf-8"><title>${title}</title>
<body style="font:16px/1.5 -apple-system,system-ui,sans-serif;max-width:32em;margin:4em auto;padding:0 1em;color:#222">
<h1 style="font-size:1.4em">${title}</h1><p>${String(text).replace(/[<>&]/g, (c) => ({ '<': '&lt;', '>': '&gt;', '&': '&amp;' }[c]))}</p></body>`;

async function startLogin(accountId, { timeoutMs = 15 * 60000 } = {}) {
  const verifier = b64url(crypto.randomBytes(64));
  const challenge = b64url(crypto.createHash('sha256').update(verifier).digest());
  const state = b64url(crypto.randomBytes(32));
  let settle;
  const done = new Promise((resolve, reject) => (settle = { resolve, reject }));
  const server = http.createServer();
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', resolve);
  });
  const port = server.address().port;
  const redirectUri = `http://127.0.0.1:${port}/oauth-callback`;
  const finish = (err, creds) => {
    clearTimeout(timer);
    server.close();
    if (err) settle.reject(err);
    else settle.resolve(creds);
  };
  const timer = setTimeout(() => finish(new Error('the sign-in was left open too long')), timeoutMs);
  server.on('request', async (req, res) => {
    const url = new URL(req.url, redirectUri);
    const reply = (status, html) => {
      res.writeHead(status, { 'content-type': 'text/html; charset=utf-8', 'content-length': Buffer.byteLength(html) });
      res.end(html);
    };
    if (url.pathname !== '/oauth-callback') return reply(404, page('Not found', 'Not found.'));
    if (url.searchParams.get('state') !== state) return reply(400, page("Sign-in didn't finish", 'The sign-in came back with the wrong state; it may belong to another attempt.'));
    const code = url.searchParams.get('code');
    if (!code) {
      const why = url.searchParams.get('error_description') || url.searchParams.get('error') || 'no code came back';
      reply(400, page("Sign-in didn't finish", why));
      return finish(new Error(why));
    }
    try {
      let creds = credentials(await tokenRequest({ grant_type: 'authorization_code', code, redirect_uri: redirectUri, code_verifier: verifier }));
      store(accountId, creds);
      creds = await setUp(accountId, creds);
      log(`google-auth: signed in ${accountId}${creds.email ? ` as ${creds.email}` : ''}`);
      reply(200, page('Signed in to Gemini', 'This Google account now joins your claude-nonstop relay. You can close this tab.'));
      finish(null, creds);
    } catch (err) {
      reply(502, page("Sign-in didn't finish", require('./causes').plain(err, 'Google')));
      finish(err);
    }
  });
  const auth = new URL(authUrl());
  for (const [k, v] of Object.entries({ client_id: findClient().id, redirect_uri: redirectUri, response_type: 'code', scope: SCOPE, access_type: 'offline', prompt: 'consent', code_challenge: challenge, code_challenge_method: 'S256', state })) auth.searchParams.set(k, v);
  return { url: auth.toString(), port, done, cancel: () => finish(new Error('sign-in cancelled')) };
}

const describe = (creds) => (!creds ? 'not signed in' : `${creds.email || 'signed in'}${creds.tier ? ` (${creds.tier})` : ''}`);

// For memory.js: the lists of models, with those that aren't on an account's plan.
const remember = () => [...modelCache].map(([id, v]) => [id, v.at, v.models, v.models.locked || []]);
const recall = (m) => m.forEach(([id, at, models, locked]) => modelCache.set(id, { at, models: Object.assign(models, { locked }) }));

module.exports = { remember, recall, findClient, stored, store, forget, refresh, current, setUp, quota, models, knownModels, pick, wrap, agentSystem, convoIds, agentCounts, familyOf, startLogin, describe, userAgent, codeAssist, codeAssistChat, meta, refreshVersion };
