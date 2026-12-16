'use strict';

// Gemini lines: a Gemini API key and a Google account (Gemini Code Assist), against a stand-in
// for both that answers the way Google's do (an event stream of generateContent chunks).

const { test, before, after } = require('node:test');
const assert = require('node:assert/strict');
const http = require('http');
const { isolate, startFakeApi, testKey, call } = require('./helpers');

isolate();

const GEMINI_KEY = (kind) => `AIzaSyTest-${kind}-${'X'.repeat(30)}`;
// Antigravity's sessionId: FNV-1a (64-bit) of the cascade_id, signed decimal.
const fnvSessionId = (cascadeId) => {
  let h = 0xcbf29ce484222325n;
  const M = (1n << 64n) - 1n;
  for (const b of Buffer.from(cascadeId, 'utf8')) {
    h = (h ^ BigInt(b)) & M;
    h = (h * 0x100000001b3n) & M;
  }
  return (h >= 1n << 63n ? h - (1n << 64n) : h).toString();
};
const UA_RE = /^antigravity\/\w+\/[\d.]+ \(aidev_client; os_type=\w+; arch=\w+; cl=\d+; auth_method=\w+\)$/;
let fake;
let api;
// What the stand-in serves, by key kind or account token: 'ok', 'tool', 'daily' (a key out of
// its daily quota), 'limit' (an account at its limit), 'nopreview' (no preview models),
// 'noxhigh' (refuses the Extra high thinking level), 'busy' (no capacity for the next
// ctl.busy requests).
function startFakeGemini() {
  const requests = [];
  const ctl = { busy: 0 };
  const server = http.createServer((req, res) => {
    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => {
      const body = JSON.parse(Buffer.concat(chunks).toString('utf8') || '{}');
      const key = String(req.headers['x-goog-api-key'] || '');
      const bearer = String(req.headers.authorization || '').replace(/^Bearer /, '');
      const codeAssist = req.url.startsWith('/v1internal');
      const kind = codeAssist ? bearer.replace('ya29.', '') : (key.match(/^AIzaSyTest-([a-z]+)-/) || [])[1];
      const model = codeAssist ? body.model : decodeURIComponent((req.url.match(/models\/([^:]+):/) || [])[1] || '');
      requests.push({ url: req.url, key, bearer, model, body, headers: req.headers });
      const json = (status, v) => {
        res.writeHead(status, { 'content-type': 'application/json' });
        res.end(JSON.stringify(v));
      };
      if (req.url === '/v1internal:fetchAvailableModels') return json(200, kind === 'claude' ? { models: { 'gemini-3-pro-high': { model: 'MODEL_PLACEHOLDER_M417', displayName: 'Gemini 3 Pro (High)', quotaInfo: { remainingFraction: 0.75 } }, 'claude-sonnet-4-6': { model: 'MODEL_PLACEHOLDER_M403', displayName: 'Claude Sonnet 4.6', quotaInfo: { remainingFraction: 1 } }, 'claude-opus-5-5-disabled': { displayName: 'Claude Opus 5.5', disabled: true, tagTitle: 'Paid plan' }, 'gemini-x-pic': { displayName: 'Pic' }, chat_20706: {}, 'gemini-2.5-flash-image': {} }, imageGenerationModelIds: ['gemini-x-pic'] } : { models: {} });
      if (req.method === 'GET') return json(kind === 'ok' ? 200 : 400, kind === 'ok' ? { models: [{ name: 'models/gemini-2.5-pro', supportedGenerationMethods: ['generateContent'] }] } : { error: { code: 400, message: 'API key not valid. Please pass a valid API key.', status: 'INVALID_ARGUMENT' } });
      if (kind === 'daily') return json(429, { error: { code: 429, message: 'Quota exceeded for metric generate_content_free_tier_requests, limit: 50 per day', status: 'RESOURCE_EXHAUSTED' } });
      if (kind === 'limit') return json(429, { error: { code: 429, message: 'You have exhausted your capacity on this model. Your quota will reset after 3h.', status: 'RESOURCE_EXHAUSTED' } });
      const level = (((codeAssist ? body.request : body) || {}).generationConfig || {}).thinkingConfig?.thinkingLevel;
      if (kind === 'busy' && ctl.busy > 0 && ctl.busy--) return json(429, { error: { code: 429, message: 'Resource has been exhausted (e.g. check quota).', status: 'RESOURCE_EXHAUSTED' } });
      if (kind === 'noxhigh' && (level === 'xhigh' || level === 100)) return json(400, { error: { code: 400, message: 'Thinking level XHIGH is not supported for this model. Please retry with other thinking level.', status: 'INVALID_ARGUMENT' } });
      if (kind === 'nopreview' && /preview/.test(model)) return json(404, { error: { code: 404, message: `models/${model} is not found for API version v1beta`, status: 'NOT_FOUND' } });
      const wrap = (r) => (codeAssist ? { response: r, traceId: 'trace-1' } : r);
      const chunk1 = { candidates: [{ content: { role: 'model', parts: [{ text: 'Hello ' }] } }], modelVersion: model, responseId: 'resp-1' };
      const parts = kind === 'tool' ? [{ functionCall: { name: 'Bash', args: { command: 'ls' } }, thoughtSignature: 'SIG-1' }] : [{ text: `from ${model}` }];
      const chunk2 = { candidates: [{ content: { role: 'model', parts }, finishReason: 'STOP' }], usageMetadata: { promptTokenCount: 7, candidatesTokenCount: 3, thoughtsTokenCount: 2 } };
      res.writeHead(200, { 'content-type': 'text/event-stream' });
      res.write(`data: ${JSON.stringify(wrap(chunk1))}\r\n\r\n`);
      res.end(`data: ${JSON.stringify(wrap(chunk2))}\r\n\r\n`);
    });
  });
  return new Promise((resolve) => server.listen(0, '127.0.0.1', () => resolve({ url: `http://127.0.0.1:${server.address().port}`, requests, ctl, close: () => new Promise((r) => server.close(r)) })));
}

before(async () => {
  fake = await startFakeGemini();
  api = await startFakeApi();
  process.env.CLAUDE_NONSTOP_GEMINI_UPSTREAM = `${fake.url}/v1beta`;
  process.env.CLAUDE_NONSTOP_CODE_ASSIST = `${fake.url}/v1internal`;
  process.env.CLAUDE_NONSTOP_UPSTREAM = api.url;
});

const vault = require('../src/vault');
const keys = require('../src/keys');
const state = require('../src/state');
const config = require('../src/config');

let server;
let base;
let token;
before(async () => {
  const { createServer, createContext } = require('../src/server');
  token = vault.loadWithTokens().gatewayToken;
  server = createServer(createContext());
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  base = `http://127.0.0.1:${server.address().port}`;
});
after(async () => {
  server.closeAllConnections();
  await new Promise((resolve) => server.close(resolve));
  await fake.close();
  await api.close();
});

// Lines in order: ['key', key] or ['google', kind] (a Google account signed in for Gemini).
function useLines(...lines) {
  const accounts = [];
  const order = [];
  const entries = [];
  const creds = {};
  lines.forEach((l, i) => {
    if (l[0] === 'google') {
      const id = `gem-${l[1]}-${i}`;
      accounts.push({ id, label: `Gemini ${l[1]}`, kind: 'gemini', provider: 'gemini', enabled: true });
      creds[id] = { google: true, client: 'antigravity', accessToken: `ya29.${l[1]}`, refreshToken: 'r', expiresAt: Date.now() + 3600000, projectId: 'proj-1', email: 'me@example.com' };
      order.push(`account:${id}`);
    } else {
      const entry = keys.newEntry(l[1], `key ${i}`, i);
      entries.push(entry);
      order.push(`key:${entry.id}`);
    }
  });
  vault.update((v) => {
    v.keys = entries;
    v.accounts = creds;
  });
  config.update((c) => {
    c.accounts = accounts;
    c.order = order;
    c.pinned = null;
  });
  state.clearCooldowns();
  fake.requests.length = 0;
  api.requests.length = 0;
}

const messages = (model = 'claude-sonnet-5-5', extra = {}) => call(`${base}/v1/messages`, {
  method: 'POST',
  headers: { authorization: `Bearer ${token}`, 'anthropic-version': '2023-06-01' },
  body: { model, max_tokens: 100, messages: [{ role: 'user', content: 'hi' }], ...extra },
});

test('Gemini and OpenAI keys are recognised, including OpenAI project keys', () => {
  assert.equal(keys.newEntry(GEMINI_KEY('ok'), 'g', 1).provider, 'gemini');
  assert.equal(keys.problemWith(GEMINI_KEY('ok')), null);
  assert.equal(keys.newEntry('sk-proj-Ab_cd-EF.gh1234567890abcdefghijKLMN', 'o', 1).provider, 'openai');
  assert.equal(keys.problemWith('sk-proj-Ab_cd-EF.gh1234567890abcdefghijKLMN'), null);
  assert.match(keys.problemWith('hello'), /Gemini keys with AQ\. or AIza/);
  // AI Studio's newer Auth keys.
  const aq = 'AQ.Ab8RN6Kx_3tqzVYp1w-0aBcDeFgHiJkLmNoPqRsTuVwXyZ0123456';
  assert.equal(keys.problemWith(aq), null);
  assert.equal(keys.newEntry(aq, 'g', 1).provider, 'gemini');
});

test('a Gemini key is tested against Google, not Anthropic', async () => {
  assert.equal((await keys.check(keys.newEntry(GEMINI_KEY('ok'), 'g', 1), config.load())).verdict, 'ok');
  const bad = await keys.check(keys.newEntry(GEMINI_KEY('bad'), 'g', 1), config.load());
  assert.equal(bad.verdict, 'used-up');
  assert.match(bad.detail, /API key not valid/);
});

test('a Claude Code request goes out on a Gemini API key, translated both ways', async () => {
  useLines(['key', GEMINI_KEY('ok')]);
  const r = await messages();
  assert.equal(r.status, 200, r.body);
  const out = JSON.parse(r.body);
  assert.equal(out.type, 'message');
  assert.equal(out.content[0].text, 'Hello from gemini-3.1-pro-preview');
  assert.equal(out.usage.output_tokens, 5);
  const sent = fake.requests[0];
  assert.equal(sent.key, GEMINI_KEY('ok'));
  assert.equal(sent.model, 'gemini-3.1-pro-preview', 'a Claude model is mapped to the Gemini default');
  assert.match(sent.url, /:streamGenerateContent\?alt=sse$/);
  assert.deepEqual(sent.body.contents, [{ role: 'user', parts: [{ text: 'hi' }] }]);
  assert.equal(state.load().inUse.line, `key:${keys.fingerprint(GEMINI_KEY('ok'))}`);
});

test('a Gemini tool call comes back as a tool_use, and its signature goes back with it', async () => {
  useLines(['key', GEMINI_KEY('tool')]);
  let r = await messages('gemini-2.5-pro', { tools: [{ name: 'Bash', description: 'run', input_schema: { $schema: 'x', type: 'object', properties: { command: { type: 'string' } } } }] });
  const out = JSON.parse(r.body);
  const call1 = out.content.find((p) => p.type === 'tool_use');
  assert.deepEqual(call1.input, { command: 'ls' });
  assert.equal(out.stop_reason, 'tool_use');
  assert.equal(fake.requests[0].model, 'gemini-2.5-pro', 'a Gemini model asked for is kept');
  assert.equal(fake.requests[0].body.tools[0].functionDeclarations[0].parametersJsonSchema.$schema, undefined);
  r = await call(`${base}/v1/messages`, {
    method: 'POST',
    headers: { authorization: `Bearer ${token}`, 'anthropic-version': '2023-06-01' },
    body: { model: 'gemini-2.5-pro', max_tokens: 100, messages: [{ role: 'user', content: 'hi' }, { role: 'assistant', content: out.content }, { role: 'user', content: [{ type: 'tool_result', tool_use_id: call1.id, content: 'a.txt' }] }] },
  });
  assert.equal(r.status, 200);
  const [, model, back] = fake.requests[1].body.contents;
  assert.equal(model.parts.find((p) => p.functionCall).thoughtSignature, 'SIG-1');
  assert.deepEqual(back.parts[0].functionResponse, { name: 'Bash', response: { output: 'a.txt' } });
});

test('a line that is not given a preview model gets the next Gemini model instead', async () => {
  useLines(['key', GEMINI_KEY('nopreview')]);
  const r = await messages();
  assert.equal(r.status, 200, r.body);
  assert.deepEqual(fake.requests.map((x) => x.model), ['gemini-3.1-pro-preview', 'gemini-3-pro-preview', 'gemini-2.5-pro']);
  assert.match(JSON.parse(r.body).content[0].text, /gemini-2\.5-pro/);
});

test('a Gemini key out of its daily quota is set aside and the next line answers', async () => {
  useLines(['key', GEMINI_KEY('daily')], ['key', testKey('ok')]);
  const r = await messages();
  assert.equal(r.status, 200, r.body);
  assert.equal(state.load().keys[keys.fingerprint(GEMINI_KEY('daily'))].verdict, 'used-up');
  assert.equal(api.requests.length, 1);
});

test('a Google account goes through Code Assist; at its limit the gateway moves on, and the cable with it', async () => {
  useLines(['google', 'ok']);
  let r = await messages();
  assert.equal(r.status, 200, r.body);
  const sent = fake.requests.find((x) => /streamGenerateContent/.test(x.url));
  assert.match(sent.url, /^\/v1internal:streamGenerateContent\?alt=sse$/);
  assert.equal(sent.bearer, 'ya29.ok');
  assert.equal(sent.body.project, 'proj-1');
  assert.deepEqual(sent.body.request.contents, [{ role: 'user', parts: [{ text: 'hi' }] }]);
  assert.match(sent.headers['user-agent'], UA_RE);
  assert.equal(sent.body.userAgent, 'antigravity');
  assert.equal(sent.body.requestType, 'agent');
  assert.match(sent.body.requestId, /^agent\/[0-9a-f-]{36}\/\d+\/[0-9a-f-]{36}\/\d+$/);
  assert.equal(sent.body.request.sessionId, fnvSessionId(sent.body.requestId.split('/')[1]));
  assert.deepEqual(sent.body.enabledCreditTypes, ['GOOGLE_ONE_AI']);
  assert.equal(JSON.parse(r.body).content[0].text, 'Hello from gemini-3.1-pro-preview');
  assert.equal(state.load().inUse.line, 'account:gem-ok-0');

  useLines(['google', 'limit'], ['key', GEMINI_KEY('ok')]);
  r = await messages();
  assert.equal(r.status, 200, r.body);
  assert.match(state.load().accounts['gem-limit-0'].reason, /usage limit reached/);
  assert.equal(state.load().inUse.line, `key:${keys.fingerprint(GEMINI_KEY('ok'))}`, 'the line in use follows the gateway to the next line');
});

test("a Google account sends Antigravity's system prompt, not the client's; the client's instructions move into the first turn", async () => {
  useLines(['google', 'ok']);
  const r = await messages('claude-sonnet-5-5', {
    system: [
      { type: 'text', text: 'x-anthropic-billing-header: cc_version=2.1.0' },
      { type: 'text', text: "You are Claude Code, Anthropic's official CLI for Claude." },
      { type: 'text', text: 'Be terse and use the tools.' },
    ],
  });
  assert.equal(r.status, 200, r.body);
  const sent = fake.requests.find((x) => /streamGenerateContent/.test(x.url));
  // systemInstruction is Antigravity's own, with no trace of the client's identity.
  const si = sent.body.request.systemInstruction.parts.map((p) => p.text).join('\n');
  assert.match(si, /You are Antigravity, a powerful agentic AI assistant designed by the Google Deepmind team\./);
  assert.doesNotMatch(si, /Claude Code/);
  // The client's own instructions ride in the first user turn, the billing header and the
  // "You are Claude Code …" identity line stripped; the real first message follows.
  const firstTurn = sent.body.request.contents[0];
  assert.equal(firstTurn.role, 'user');
  const text = firstTurn.parts.map((p) => p.text).join('\n');
  assert.match(text, /Be terse and use the tools\./);
  assert.match(text, /\bhi\b/);
  assert.doesNotMatch(text, /You are Claude Code/);
  assert.doesNotMatch(text, /x-anthropic-billing-header/);
});

test('a Gemini API key is plain API: the client system prompt is sent as is, not Antigravity', async () => {
  useLines(['key', GEMINI_KEY('ok')]);
  const r = await messages('gemini-2.5-pro', { system: "You are Claude Code, Anthropic's official CLI for Claude." });
  assert.equal(r.status, 200, r.body);
  const sent = fake.requests.find((x) => /streamGenerateContent/.test(x.url));
  const si = sent.body.systemInstruction.parts.map((p) => p.text).join('\n');
  assert.match(si, /You are Claude Code/);
  assert.doesNotMatch(si, /You are Antigravity/);
  // A key keeps the lower-case thinking level the public API takes, and sends no agent envelope.
  assert.equal(sent.body.request, undefined);
});

test("a Google account carries Antigravity's conversation labels, model_enum and fixed sessionId", async () => {
  useLines(['google', 'claude']);
  // A Gemini model offered by the account: labels say it isn't Claude; the thinking level is UPPER.
  let r = await messages('gemini-3-pro-high', { thinking: { type: 'adaptive' }, output_config: { effort: 'high' } });
  assert.equal(r.status, 200, r.body);
  let sent = fake.requests.find((x) => /streamGenerateContent/.test(x.url));
  assert.match(sent.body.requestId, /^agent\/[0-9a-f-]{36}\/\d+\/[0-9a-f-]{36}\/1$/);
  const rq = sent.body.request;
  assert.equal(rq.generationConfig.thinkingConfig.thinkingLevel, 'HIGH');
  const L = rq.labels;
  assert.ok(L, 'labels present');
  assert.equal(rq.sessionId, fnvSessionId(L.cascade_id));
  assert.equal(L.trajectory_source, 'CORTEX_TRAJECTORY_SOURCE_CLI');
  assert.equal(L.model_enum, 'MODEL_PLACEHOLDER_M417');
  assert.equal(L.cascade_id, L.root_cascade_id);
  assert.equal(L.cascade_id, sent.body.requestId.split('/')[1]);
  assert.equal(L.request_id, `${L.trajectory_id}-0`);
  assert.equal(L.last_step_index, '0');
  assert.equal(L.used_claude, 'false');
  assert.equal(L.used_non_gemini_model, 'false');
  assert.deepEqual(Object.keys(L), [...Object.keys(L)].sort(), 'label keys are sorted like a Go map');

  // A Claude model through the same account: labels flip, model_enum follows the catalog.
  fake.requests.length = 0;
  r = await messages('claude-sonnet-4-6');
  assert.equal(r.status, 200, r.body);
  sent = fake.requests.find((x) => /streamGenerateContent/.test(x.url));
  assert.equal(sent.body.request.labels.model_enum, 'MODEL_PLACEHOLDER_M403');
  assert.equal(sent.body.request.labels.used_claude, 'true');
  assert.equal(sent.body.request.labels.used_non_gemini_model, 'true');
});

test('a Google account sends tool parameters in Antigravity\'s classic form, with a fallback', async () => {
  useLines(['google', 'claude']);
  const r = await messages('gemini-3-pro-high', { tools: [
    { name: 'Bash', description: 'run', input_schema: { type: 'object', properties: { command: { type: 'string' }, n: { type: ['integer', 'null'] } }, required: ['command'] } },
    { name: 'Weird', description: 'w', input_schema: { type: 'object', properties: { x: { $ref: '#/$defs/y' } } } },
  ] });
  assert.equal(r.status, 200, r.body);
  const sent = fake.requests.find((x) => /streamGenerateContent/.test(x.url));
  const decls = sent.body.request.tools[0].functionDeclarations;
  // Classic Schema: uppercase types, nullable, and no parametersJsonSchema on the convertible tool.
  assert.equal(decls[0].parametersJsonSchema, undefined);
  assert.equal(decls[0].parameters.type, 'OBJECT');
  assert.equal(decls[0].parameters.properties.command.type, 'STRING');
  assert.equal(decls[0].parameters.properties.n.type, 'INTEGER');
  assert.equal(decls[0].parameters.properties.n.nullable, true);
  assert.deepEqual(decls[0].parameters.required, ['command']);
  // A schema the classic form can't carry falls back to parametersJsonSchema, never dropped.
  assert.equal(decls[1].parameters, undefined);
  assert.ok(decls[1].parametersJsonSchema, 'the $ref tool falls back');
});

test('the model list offers Gemini models once a Gemini line is in the order', async () => {
  useLines(['key', GEMINI_KEY('ok')]);
  const r = await call(`${base}/v1/models`, { headers: { authorization: `Bearer ${token}` } });
  const ids = JSON.parse(r.body).data.map((m) => m.id);
  assert.ok(ids.includes('gemini-3.1-pro-preview'));
  assert.ok(ids.includes('gemini-2.5-pro'));
});

test('a Gemini quota 429 tries the next model first; a per-minute 429 does not set the key aside', async () => {
  const gw = require('../src/translate/gemini');
  assert.ok(gw);
  const p = require('../src/providers').gemini;
  assert.equal(p.isQuota('Quota exceeded ... limit: 50 per day'), true);
  assert.equal(p.isQuota('Quota exceeded for metric requests per minute'), false);
  assert.equal(p.isQuota('No capacity available for model gemini-3-pro-preview'), false);
});

test("reasoning another provider wrote is dropped before the conversation goes back to Claude", async () => {
  useLines(['key', testKey('ok')]);
  const r = await call(`${base}/v1/messages`, {
    method: 'POST',
    headers: { authorization: `Bearer ${token}`, 'anthropic-version': '2023-06-01' },
    body: { model: 'claude-sonnet-5-5', max_tokens: 50, messages: [{ role: 'user', content: 'hi' }, { role: 'assistant', content: [{ type: 'thinking', thinking: 'from gemini', signature: '' }, { type: 'text', text: 'hello' }] }, { role: 'user', content: 'again' }] },
  });
  assert.equal(r.status, 200);
  const sent = JSON.parse(api.requests[api.requests.length - 1].body);
  assert.deepEqual(sent.messages[1].content, [{ type: 'text', text: 'hello' }]);
});

test('a split multi-byte character in a stream comes out whole', () => {
  const sse = require('../src/translate/sse');
  const parse = sse.parser();
  const bytes = Buffer.from('data: {"t":"a—b"}\n\n');
  const cut = bytes.indexOf(0xe2) + 1;
  const out = [...parse(bytes.subarray(0, cut)), ...parse(bytes.subarray(cut))];
  assert.equal(JSON.parse(out[0].data).t, 'a—b');
});

test('a Google account serves the models Code Assist offers it, Claude ones included', async () => {
  useLines(['google', 'claude']);
  let r = await messages('claude-sonnet-4-6');
  assert.equal(r.status, 200, r.body);
  let sent = fake.requests.filter((x) => /streamGenerateContent/.test(x.url));
  assert.equal(sent[0].model, 'claude-sonnet-4-6', 'a model the account offers is kept');
  fake.requests.length = 0;
  r = await messages('claude-sonnet-5-5');
  sent = fake.requests.filter((x) => /streamGenerateContent/.test(x.url));
  assert.equal(sent[0].model, 'gemini-3-pro-high', "a model it doesn't offer gets its own Gemini Pro");
  const googleAuth = require('../src/google-auth');
  assert.deepEqual(googleAuth.knownModels('gem-claude-0').map((m) => m.id), ['gemini-3-pro-high', 'claude-sonnet-4-6']);
  assert.deepEqual(await googleAuth.quota(vault.load().accounts['gem-claude-0']), { 'gemini-3-pro-high': { pct: 25, resetsAt: null }, 'claude-sonnet-4-6': { pct: 0, resetsAt: null } });
  // Kept for the Settings picker, which lists them under the account, and for /v1/models.
  assert.deepEqual(state.load().googleModels['gem-claude-0'].list, [['gemini-3-pro-high', 'Gemini 3 Pro (High)'], ['claude-sonnet-4-6', 'Claude Sonnet 4.6']]);
  const ids = JSON.parse((await call(`${base}/v1/models`, { headers: { authorization: `Bearer ${token}` } })).body).data.map((m) => m.id);
  assert.ok(ids.includes('claude-sonnet-4-6') && ids.includes('gemini-3-pro-high'));
  // Listed by Google but not on the plan: kept with Google's reason, shown greyed out in
  // Settings, logged, and never offered to tools or sent.
  assert.deepEqual(state.load().googleModels['gem-claude-0'].locked, [['claude-opus-5-5-disabled', 'Claude Opus 5.5', 'Paid plan']]);
  assert.ok(!ids.includes('claude-opus-5-5-disabled'));
  const ui = require('../src/ui');
  const { createContext } = require('../src/server');
  const picker = (await ui.route('GET', '/api/state', {}, createContext())).settings.modelChoices.gemini.filter((m) => m[2] === 'Google account: Gemini claude');
  assert.deepEqual(picker.map((m) => m[0]), ['gemini-3-pro-high', 'claude-sonnet-4-6', 'claude-opus-5-5-disabled']);
  assert.equal(picker[2][3], 'Paid plan');
  const logged = require('fs').readFileSync(require('../src/paths').LOG, 'utf8');
  assert.match(logged, /gem-claude-0 is offered 2 models: gemini-3-pro-high, claude-sonnet-4-6; listed but not on its plan: claude-opus-5-5-disabled \(Paid plan\)/);
});

test('a Google sign-in opens with Antigravity\'s client and scopes, and needs nothing installed', async () => {
  const googleAuth = require('../src/google-auth');
  const login = await googleAuth.startLogin('gem-new');
  try {
    const u = new URL(login.url);
    assert.equal(u.searchParams.get('client_id'), googleAuth.findClient().id);
    assert.match(u.searchParams.get('client_id'), /\.apps\.googleusercontent\.com$/);
    assert.match(u.searchParams.get('scope'), /cclog.*experimentsandconfigs/);
    assert.match(u.searchParams.get('redirect_uri'), /^http:\/\/127\.0\.0\.1:\d+\/oauth-callback$/);
    assert.equal(u.searchParams.get('access_type'), 'offline');
  } finally {
    login.cancel();
    await login.done.catch(() => {});
  }
});

test('a sign-in from the old Gemini CLI client asks for a new sign-in instead of failing vaguely', async () => {
  const googleAuth = require('../src/google-auth');
  vault.update((v) => (v.accounts['gem-old'] = { google: true, accessToken: 'x', refreshToken: 'r', expiresAt: 0 }));
  await assert.rejects(googleAuth.refresh('gem-old'), /signed in the old way.*Sign in to it again/);
});

test("a Google account Code Assist won't serve gets Google's own reason, not a vague one", async () => {
  const googleAuth = require('../src/google-auth');
  let metadata = null;
  const srv = http.createServer((req, res) => {
    let b = '';
    req.on('data', (c) => (b += c));
    req.on('end', () => {
      metadata = JSON.parse(b || '{}').metadata;
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ allowedTiers: [{ id: 'standard-tier', name: 'Gemini Code Assist', userDefinedCloudaicompanionProject: true, isDefault: true }], ineligibleTiers: [{ reasonCode: 'INELIGIBLE_ACCOUNT', reasonMessage: 'Your account is not eligible.', tierId: 'free-tier', tierName: 'Gemini Code Assist for individuals' }] }));
    });
  });
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const before = process.env.CLAUDE_NONSTOP_CODE_ASSIST;
  process.env.CLAUDE_NONSTOP_CODE_ASSIST = `http://127.0.0.1:${srv.address().port}/v1internal`;
  try {
    await assert.rejects(googleAuth.setUp('gem-x', { accessToken: 't' }), /Cloud project of its own.*not eligible.*Gemini API key/s);
    assert.deepEqual(metadata, googleAuth.meta());
    assert.equal(metadata.ideType, 'ANTIGRAVITY');
  } finally {
    process.env.CLAUDE_NONSTOP_CODE_ASSIST = before;
    srv.close();
  }
});

test('a Google account with no capacity just now is asked again, then on another model', async () => {
  process.env.CLAUDE_NONSTOP_GEMINI_RETRY_MS = '5';
  try {
    useLines(['google', 'busy']);
    fake.ctl.busy = 1;
    let r = await messages();
    assert.equal(r.status, 200);
    const chats = () => fake.requests.filter((q) => /GenerateContent/.test(q.url));
    assert.equal(chats().length, 2);
    assert.equal(chats()[0].model, chats()[1].model, 'the same model once more first');

    useLines(['google', 'busy']);
    fake.ctl.busy = 2;
    r = await messages();
    assert.equal(r.status, 200);
    const sent = chats().map((q) => q.model);
    assert.equal(sent.length, 3);
    assert.equal(sent[0], sent[1]);
    assert.notEqual(sent[2], sent[0], 'then another model');

    // Still no capacity after that: the client is told to retry, as before.
    useLines(['google', 'busy']);
    fake.ctl.busy = 10;
    r = await messages();
    assert.equal(r.status, 429);
    assert.equal(chats().length, 4);
  } finally {
    fake.ctl.busy = 0;
    delete process.env.CLAUDE_NONSTOP_GEMINI_RETRY_MS;
  }
});

test("a Google account talks to the address Antigravity would: prod only under Google Cloud's terms", async () => {
  const googleAuth = require('../src/google-auth');
  const before = process.env.CLAUDE_NONSTOP_CODE_ASSIST;
  delete process.env.CLAUDE_NONSTOP_CODE_ASSIST;
  try {
    assert.equal(googleAuth.codeAssistChat({}), 'https://daily-cloudcode-pa.googleapis.com/v1internal');
    assert.equal(googleAuth.codeAssistChat({ gcpTos: false }), 'https://daily-cloudcode-pa.googleapis.com/v1internal');
    assert.equal(googleAuth.codeAssistChat({ gcpTos: true }), 'https://cloudcode-pa.googleapis.com/v1internal');
    assert.equal(googleAuth.codeAssist(), 'https://cloudcode-pa.googleapis.com/v1internal');
  } finally {
    process.env.CLAUDE_NONSTOP_CODE_ASSIST = before;
  }
  // Set-up records which: an AI Pro plan isn't under them, a Cloud one is.
  for (const [paidTier, want] of [[{ id: 'g1-pro-tier', name: 'Google AI Pro' }, false], [{ id: 'standard-tier', usesGcpTos: true }, true]]) {
    const srv = http.createServer((req, res) => {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ cloudaicompanionProject: 'p-1', currentTier: { id: 'free-tier', name: 'Antigravity' }, paidTier }));
    });
    await new Promise((r) => srv.listen(0, '127.0.0.1', r));
    process.env.CLAUDE_NONSTOP_CODE_ASSIST = `http://127.0.0.1:${srv.address().port}/v1internal`;
    try {
      const creds = await googleAuth.setUp(`gem-tos-${want}`, { accessToken: 't', client: 'antigravity' });
      assert.equal(creds.gcpTos, want);
      assert.equal(creds.projectId, 'p-1');
    } finally {
      process.env.CLAUDE_NONSTOP_CODE_ASSIST = before;
      srv.close();
    }
  }
});

test('a free-tier account is set up the way Antigravity does it', async () => {
  const googleAuth = require('../src/google-auth');
  const calls = [];
  const srv = http.createServer((req, res) => {
    let b = '';
    req.on('data', (c) => (b += c));
    req.on('end', () => {
      calls.push([req.url, JSON.parse(b || '{}')]);
      res.writeHead(200, { 'content-type': 'application/json' });
      if (req.url.endsWith(':loadCodeAssist')) return res.end(JSON.stringify({ allowedTiers: [{ id: 'free-tier', name: 'Free', isDefault: true }], ineligibleTiers: [{ tierId: 'standard-tier', reasonMessage: 'needs a licence' }] }));
      res.end(JSON.stringify({ done: true, response: { cloudaicompanionProject: { id: 'managed-123' } } }));
    });
  });
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const before = process.env.CLAUDE_NONSTOP_CODE_ASSIST;
  process.env.CLAUDE_NONSTOP_CODE_ASSIST = `http://127.0.0.1:${srv.address().port}/v1internal`;
  try {
    const creds = await googleAuth.setUp('gem-free', { accessToken: 't', client: 'antigravity' });
    assert.equal(creds.projectId, 'managed-123');
    assert.equal(creds.tier, 'Free');
    assert.deepEqual(calls[1][1], { tierId: 'free-tier', metadata: googleAuth.meta() });
  } finally {
    process.env.CLAUDE_NONSTOP_CODE_ASSIST = before;
    srv.close();
  }
});

test("a Google account is sent as the current Antigravity, read from its download page", async () => {
  const googleAuth = require('../src/google-auth');
  const srv = http.createServer((req, res) => {
    res.writeHead(200, { 'content-type': 'text/html' });
    res.end('<a href="https://x/antigravity/stable/2.9.4-1/a.dmg">old</a><a href="https://x/antigravity/stable/9.12.0-5/a.dmg">new</a>');
  });
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  process.env.CLAUDE_NONSTOP_ANTIGRAVITY_PAGE = `http://127.0.0.1:${srv.address().port}/download/`;
  try {
    // refreshVersion still tracks the IDE's own version for reference.
    assert.equal(await googleAuth.refreshVersion(), '9.12.0');
    assert.equal(state.load().antigravityVersion, '9.12.0');
    // The agent User-Agent is the captured agy form (not the IDE download version); metadata is bare.
    assert.match(googleAuth.userAgent(), UA_RE);
    assert.deepEqual(googleAuth.meta(), { ideType: 'ANTIGRAVITY' });
  } finally {
    delete process.env.CLAUDE_NONSTOP_ANTIGRAVITY_PAGE;
    srv.close();
  }
});

test('the Google client ships sealed and is unsealed into the vault on first use', () => {
  const sealed = require('../src/sealed');
  const blob = sealed.seal({ id: 'a.apps.googleusercontent.com', secret: 's3cret' });
  assert.ok(!blob.includes('s3cret') && !blob.includes('googleusercontent'));
  assert.deepEqual(sealed.unseal(blob), { id: 'a.apps.googleusercontent.com', secret: 's3cret' });
  assert.throws(() => sealed.unseal(`${blob.slice(0, -4)}AAAA`), /damaged/);
  // Neither the shipped file nor google-auth.js has the client written out.
  const fs = require('fs');
  for (const f of ['src/oauth-clients.js', 'src/google-auth.js']) assert.doesNotMatch(fs.readFileSync(require('path').join(__dirname, '..', f), 'utf8'), /GOCSPX-|\d{6,}-\w+\.apps\.googleusercontent\.com/);
  const googleAuth = require('../src/google-auth');
  const c = googleAuth.findClient();
  assert.match(c.id, /\.apps\.googleusercontent\.com$/);
  assert.ok(c.secret.length > 10);
  const kept = vault.load().oauthClients['gemini:antigravity'];
  assert.equal(kept.id, c.id);
  assert.equal(kept.sealed, sealed.fingerprint(require('../src/oauth-clients').antigravity));
});

test('the effort set in Settings goes out on each kind of line; Tool decides leaves the client its own', async () => {
  const setEffort = (efforts) => config.update((c) => (c.efforts = { anthropic: '', openai: '', gemini: '', ...efforts }));
  try {
    // A Gemini line: always, as Gemini models always think.
    useLines(['key', GEMINI_KEY('ok')]);
    setEffort({ gemini: 'low' });
    await messages();
    assert.deepEqual(fake.requests[0].body.generationConfig.thinkingConfig, { includeThoughts: true, thinkingLevel: 'low' });

    // A Claude line, passed through: a request that thinks gets the effort; one that doesn't stays as it was.
    useLines(['key', testKey('ok')]);
    setEffort({ anthropic: 'max' });
    await messages('claude-sonnet-5-5', { thinking: { type: 'adaptive' }, output_config: { effort: 'low' } });
    let sent = JSON.parse(api.requests[api.requests.length - 1].body);
    assert.deepEqual(sent.thinking, { type: 'adaptive' });
    assert.equal(sent.output_config.effort, 'max');
    await messages('claude-sonnet-5-5');
    sent = JSON.parse(api.requests[api.requests.length - 1].body);
    assert.equal(sent.output_config, undefined, 'a request that does not think is left alone');

    // Tool decides: the client's own effort.
    setEffort({});
    await messages('claude-sonnet-5-5', { thinking: { type: 'adaptive' }, output_config: { effort: 'low' } });
    assert.equal(JSON.parse(api.requests[api.requests.length - 1].body).output_config.effort, 'low');

    // Claude Code's own effort now reaches a Gemini line too.
    useLines(['key', GEMINI_KEY('ok')]);
    await messages('claude-sonnet-5-5', { thinking: { type: 'adaptive' }, output_config: { effort: 'low' } });
    assert.equal(fake.requests[0].body.generationConfig.thinkingConfig.thinkingLevel, 'low');

    // Antigravity's four levels; Claude Code's Max is Extra high.
    for (const [effort, level] of [['medium', 'medium'], ['high', 'high'], ['xhigh', 'xhigh'], ['max', 'xhigh']]) {
      await messages('claude-sonnet-5-5', { thinking: { type: 'adaptive' }, output_config: { effort } });
      assert.equal(fake.requests[fake.requests.length - 1].body.generationConfig.thinkingConfig.thinkingLevel, level, effort);
    }
  } finally {
    setEffort({});
  }
});

test('a model that refuses Extra high is asked again at High, and remembered', async () => {
  const setEffort = (efforts) => config.update((c) => (c.efforts = { anthropic: '', openai: '', gemini: '', ...efforts }));
  try {
    useLines(['key', GEMINI_KEY('noxhigh')]);
    setEffort({ gemini: 'xhigh' });
    const r = await messages();
    assert.equal(r.status, 200);
    assert.deepEqual(fake.requests.map((q) => q.body.generationConfig.thinkingConfig.thinkingLevel), ['xhigh', 'high']);
    assert.equal(new Set(fake.requests.map((q) => q.model)).size, 1, 'the same model, not another one');
    fake.requests.length = 0;
    await messages();
    assert.deepEqual(fake.requests.map((q) => q.body.generationConfig.thinkingConfig.thinkingLevel), ['high'], 'the next request goes straight to High');
  } finally {
    setEffort({});
  }
});

test('Settings takes only the efforts a kind of line offers', async () => {
  const ui = require('../src/ui');
  const { createContext } = require('../src/server');
  const ctx = createContext();
  await ui.route('PATCH', '/api/settings', { efforts: { anthropic: 'xhigh', gemini: 'high' } }, ctx);
  assert.deepEqual(config.load().efforts, { anthropic: 'xhigh', openai: '', gemini: 'high' });
  await assert.rejects(ui.route('PATCH', '/api/settings', { efforts: { gemini: 'max' } }, ctx), /don't take that effort/);
  const s = await ui.route('GET', '/api/state', {}, ctx);
  assert.deepEqual(s.settings.effortChoices.gemini.map(([v]) => v), ['low', 'medium', 'high', 'xhigh']);
  await ui.route('PATCH', '/api/settings', { efforts: { anthropic: '', gemini: '' } }, ctx);
});
