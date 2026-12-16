'use strict';

// Google's Gemini format (generateContent / streamGenerateContent), as a wire only: requests
// from any client are written in it, and its answers read back. The Gemini API (an API key)
// and Gemini Code Assist (a Google account signed in the way Antigravity does) both speak it;
// Code Assist wraps the request as { model, project, request } and each answer as
// { response }, which gateway.js adds and readers here take off.
//
// Gemini 3 models sign each tool call (thoughtSignature) and refuse a conversation that hands
// a call back without its signature. Signatures are kept here by tool call id while the
// gateway runs; a call from before (or from another provider) gets the placeholder Google
// documents for exactly that case.

const crypto = require('crypto');
const ir = require('./ir');
const sse = require('./sse');

const SKIP_SIGNATURE = 'skip_thought_signature_validator';
const signatures = new Map();
const remember = (id, signature) => {
  if (!signature) return;
  signatures.set(id, signature);
  if (signatures.size > 5000) signatures.delete(signatures.keys().next().value);
};

// JSON Schema keywords Gemini's function declarations refuse.
// A request's effort as a Gemini 3+ thinking level (Gemini 4 refuses MINIMAL).
const THINKING_LEVEL = { none: 'low', minimal: 'low', low: 'low', medium: 'medium', high: 'high', xhigh: 'xhigh', max: 'xhigh' };
// Antigravity's wire form of that level for Code Assist (the `agent` path): LOW/MEDIUM/HIGH, and the
// number 100 for Extra high. A plain Gemini API key keeps the lower-case level the public API takes.
const THINKING_WIRE = { low: 'LOW', medium: 'MEDIUM', high: 'HIGH', xhigh: 100 };

const DROP_SCHEMA = new Set(['$schema', '$id', '$comment', 'examples']);
function cleanSchema(schema) {
  if (Array.isArray(schema)) return schema.map(cleanSchema);
  if (!schema || typeof schema !== 'object') return schema;
  const out = {};
  for (const [k, v] of Object.entries(schema)) if (!DROP_SCHEMA.has(k)) out[k] = cleanSchema(v);
  return out;
}

// Antigravity sends tool parameters as a classic Gemini Schema (uppercase `type`, `OBJECT`/`STRING`/…),
// not the newer `parametersJsonSchema`. toGeminiSchema converts a JSON Schema to that form. It throws
// FALLBACK when it meets a construct the classic Schema can't carry ($ref/allOf/not and the like), and
// the caller then sends that one tool as `parametersJsonSchema` instead — matching Antigravity where it
// can, never dropping a tool. The field order mirrors the proto's own (type, format, description,
// nullable, enum, items, properties, required, then constraints) so the bytes line up with Antigravity's.
const FALLBACK = Symbol('schema-fallback');
const TYPE_ENUM = { string: 'STRING', number: 'NUMBER', integer: 'INTEGER', boolean: 'BOOLEAN', array: 'ARRAY', object: 'OBJECT', null: 'TYPE_UNSPECIFIED' };
// Formats the classic Schema keeps, by type; others are dropped (Gemini rejects unknown formats).
const OK_FORMAT = { STRING: new Set(['date-time', 'enum']), NUMBER: new Set(['float', 'double']), INTEGER: new Set(['int32', 'int64']) };
function toGeminiSchema(schema) {
  if (!schema || typeof schema !== 'object') throw FALLBACK;
  if ('$ref' in schema || 'allOf' in schema || 'not' in schema || 'patternProperties' in schema || 'dependencies' in schema || 'if' in schema) throw FALLBACK;

  // type: a string, or an array like ["string","null"] (→ STRING + nullable). Infer when absent.
  let rawType = schema.type;
  let nullable = false;
  if (Array.isArray(rawType)) {
    const real = rawType.filter((t) => t !== 'null');
    if (rawType.includes('null')) nullable = true;
    if (real.length > 1) throw FALLBACK; // a true union needs anyOf, not a single type
    rawType = real[0];
  }
  let type = rawType ? TYPE_ENUM[rawType] : undefined;
  if (!type) {
    if (schema.properties || schema.required) type = 'OBJECT';
    else if (schema.items) type = 'ARRAY';
    else if (Array.isArray(schema.enum)) type = 'STRING';
  }

  const out = {};
  if (type && type !== 'TYPE_UNSPECIFIED') out.type = type;
  if (typeof schema.format === 'string' && type && OK_FORMAT[type] && OK_FORMAT[type].has(schema.format)) out.format = schema.format;
  if (typeof schema.description === 'string') out.description = schema.description;
  if (nullable || schema.nullable === true) out.nullable = true;
  const enumVals = Array.isArray(schema.enum) ? schema.enum : ('const' in schema ? [schema.const] : null);
  if (enumVals) out.enum = enumVals.map((v) => String(v));
  if (schema.items) out.items = toGeminiSchema(schema.items);
  if (schema.properties && typeof schema.properties === 'object') {
    out.properties = {};
    for (const [k, v] of Object.entries(schema.properties)) out.properties[k] = toGeminiSchema(v);
  }
  if (Array.isArray(schema.required)) out.required = schema.required.slice();
  // oneOf is approximated as anyOf (Gemini has no oneOf); anyOf recurses.
  const union = schema.anyOf || schema.oneOf;
  if (Array.isArray(union)) out.anyOf = union.map(toGeminiSchema);
  // Scalar constraints the classic Schema carries.
  for (const k of ['minimum', 'maximum', 'minItems', 'maxItems', 'minLength', 'maxLength', 'minProperties', 'maxProperties', 'pattern']) {
    if (k in schema && schema[k] != null) out[k] = schema[k];
  }
  if (!Object.keys(out).length) out.type = 'OBJECT';
  return out;
}

// A tool's parameters for the agent (Antigravity) path: classic `parameters`, or `parametersJsonSchema`
// as a fallback for the few schemas the classic form can't hold.
function toolParameters(params) {
  const schema = cleanSchema(params || { type: 'object', properties: {} });
  try {
    return { parameters: toGeminiSchema(schema) };
  } catch (e) {
    if (e === FALLBACK) return { parametersJsonSchema: schema };
    throw e;
  }
}

const resultText = (content) => (typeof content === 'string' ? content : Array.isArray(content) ? content.map((p) => (p.type === 'text' ? p.text : p.type === 'image' ? '[image]' : '')).join('\n') : JSON.stringify(content ?? ''));

// Gemini names: letters, digits, _ . : - and up to 64 of them, starting with a letter or _.
const toolName = (name) => {
  const n = String(name || 'tool').replace(/[^A-Za-z0-9_.:-]/g, '_');
  return (/^[A-Za-z_]/.test(n) ? n : `_${n}`).slice(0, 64);
};

function writeRequest(req, { model = req.model, agent = false } = {}) {
  const names = new Map(); // tool call id -> name, for the function responses that follow
  const contents = [];
  for (const m of req.messages || []) {
    const role = m.role === 'assistant' ? 'model' : 'user';
    const parts = [];
    let signed = false;
    for (const p of m.content || []) {
      if (p.type === 'text' && p.text) parts.push({ text: p.text });
      else if (p.type === 'image') parts.push(p.data ? { inlineData: { mimeType: p.mediaType || 'image/png', data: p.data } } : { text: `[image: ${p.url}]` });
      else if (p.type === 'tool_use') {
        names.set(p.id, toolName(p.name));
        const part = { functionCall: { name: toolName(p.name), args: p.input && typeof p.input === 'object' ? p.input : {} } };
        // The first call of each turn carries the signature; Gemini checks only that one.
        if (!signed) {
          part.thoughtSignature = signatures.get(p.id) || SKIP_SIGNATURE;
          signed = true;
        }
        parts.push(part);
      } else if (p.type === 'tool_result') {
        const text = resultText(p.content);
        parts.push({ functionResponse: { name: names.get(p.toolUseId) || 'tool', response: p.isError ? { error: text } : { output: text } } });
      }
    }
    if (!parts.length) continue;
    const last = contents[contents.length - 1];
    if (last && last.role === role) last.parts.push(...parts);
    else contents.push({ role, parts });
  }
  if (!contents.length || contents[0].role !== 'user') contents.unshift({ role: 'user', parts: [{ text: '(continue)' }] });

  const out = { contents };
  if (req.system) out.systemInstruction = { role: 'user', parts: [{ text: String(req.system) }] };
  if (req.tools && req.tools.length) {
    out.tools = [{ functionDeclarations: req.tools.map((t) => ({
      name: toolName(t.name),
      description: t.description || '',
      // Agent path matches Antigravity's classic `parameters`; the plain API key keeps `parametersJsonSchema`.
      ...(agent ? toolParameters(t.parameters) : { parametersJsonSchema: cleanSchema(t.parameters || { type: 'object', properties: {} }) }),
    })) }];
    const c = req.toolChoice;
    if (c === 'none') out.toolConfig = { functionCallingConfig: { mode: 'NONE' } };
    else if (c === 'required') out.toolConfig = { functionCallingConfig: { mode: 'ANY' } };
    else if (c && typeof c === 'object' && c.name) out.toolConfig = { functionCallingConfig: { mode: 'ANY', allowedFunctionNames: [toolName(c.name)] } };
  }
  const effort = req.reasoning && req.reasoning.effort;
  let maxOutputTokens = req.maxTokens || 0;
  let thinkingConfig = null;
  if (/gemini-2\.5/.test(String(model))) {
    thinkingConfig = { includeThoughts: true, ...(effort ? { thinkingBudget: { minimal: 512, low: 2048, medium: 8192, high: 24576, xhigh: 32768, max: 32768 }[effort] || 8192 } : {}) };
  } else if (/gemini-[3-9]/.test(String(model))) {
    // Antigravity's levels: low, medium, high and xhigh ("Extra high", which only some models take;
    // the gateway asks again at high when it's refused). On the agent path they go out in
    // Antigravity's wire form (LOW/MEDIUM/HIGH, 100 for Extra high).
    const level = THINKING_LEVEL[effort] || 'high';
    thinkingConfig = { includeThoughts: true, ...(effort ? { thinkingLevel: agent ? THINKING_WIRE[level] ?? 'HIGH' : level } : {}) };
  } else if (/^claude.*thinking/.test(String(model))) {
    // A Claude thinking model through Code Assist (a Google account) takes a budget, and
    // room for an answer after it.
    const budget = { minimal: 1024, low: 4096, medium: 8192, high: 16384, xhigh: 32000, max: 32000 }[effort] || 8192;
    thinkingConfig = { includeThoughts: true, thinkingBudget: budget };
    if (!maxOutputTokens || maxOutputTokens <= budget) maxOutputTokens = budget + 8192;
  }
  // Antigravity's generationConfig order: maxOutputTokens, thinkingConfig, then the sampling fields.
  // It sends no stopSequences, so the agent path leaves them off.
  const gen = {};
  if (maxOutputTokens) gen.maxOutputTokens = maxOutputTokens;
  if (thinkingConfig) gen.thinkingConfig = thinkingConfig;
  if (typeof req.temperature === 'number') gen.temperature = req.temperature;
  if (typeof req.topP === 'number') gen.topP = req.topP;
  if (!agent && req.stop && req.stop.length) gen.stopSequences = req.stop.slice(0, 5);
  if (Object.keys(gen).length) out.generationConfig = gen;
  return out;
}

// --------------------------------------------------------------- answers

const unwrap = (j) => (j && j.response && (j.response.candidates || j.response.usageMetadata) ? { ...j.response, responseId: j.response.responseId || j.traceId } : j);

const readUsage = (u) => ({
  input: (u && u.promptTokenCount) || 0,
  output: ((u && u.candidatesTokenCount) || 0) + ((u && u.thoughtsTokenCount) || 0),
  cacheRead: (u && u.cachedContentTokenCount) || 0,
  cacheWrite: 0,
});

const STOPS = { MAX_TOKENS: 'max_tokens', STOP: 'end_turn' };

// Turns Gemini answer chunks into shared events. Used for a stream and for a whole answer.
function chunkReader() {
  let started = false;
  let textOpen = false;
  let tools = 0;
  let usage = null;
  let stopped = false;
  return (raw) => {
    const out = [];
    if (raw && raw.error) {
      out.push({ type: 'error', message: raw.error.message || 'Gemini error', code: raw.error.status || raw.error.code });
      return out;
    }
    const j = unwrap(raw);
    if (!j) return out;
    if (!started) {
      started = true;
      out.push({ type: 'start', id: j.responseId || ir.newId('msg'), model: j.modelVersion });
    }
    if (j.usageMetadata) usage = readUsage(j.usageMetadata);
    const cand = (j.candidates || [])[0];
    for (const part of (cand && cand.content && cand.content.parts) || []) {
      if (part.thought && part.text) {
        out.push({ type: 'thinking', delta: part.text });
      } else if (typeof part.text === 'string' && part.text) {
        if (!textOpen) {
          out.push({ type: 'text_start' });
          textOpen = true;
        }
        out.push({ type: 'text', delta: part.text });
      } else if (part.functionCall) {
        if (textOpen) {
          out.push({ type: 'text_end' });
          textOpen = false;
        }
        const id = part.functionCall.id || `toolu_${crypto.randomBytes(12).toString('hex')}`;
        remember(id, part.thoughtSignature);
        tools++;
        out.push({ type: 'tool_start', id, name: part.functionCall.name });
        out.push({ type: 'tool_args', delta: JSON.stringify(part.functionCall.args || {}) });
        out.push({ type: 'tool_end' });
      }
    }
    if (cand && cand.finishReason && !stopped) {
      stopped = true;
      if (textOpen) {
        out.push({ type: 'text_end' });
        textOpen = false;
      }
      if (usage) out.push({ type: 'usage', usage });
      const reason = cand.finishReason;
      if (!tools && !STOPS[reason] && reason !== 'FINISH_REASON_UNSPECIFIED') out.push({ type: 'error', message: `Gemini stopped the answer (${reason})`, code: reason });
      out.push({ type: 'stop', stopReason: tools ? 'tool_use' : STOPS[reason] || 'end_turn' });
    }
    return out;
  };
}

function streamReader() {
  const parse = sse.parser();
  const read = chunkReader();
  return (chunk) => {
    const out = [];
    for (const record of parse(chunk)) {
      const j = sse.json(record);
      if (j) out.push(...read(j));
    }
    return out;
  };
}

function readAnswer(json) {
  const c = ir.collector();
  const read = chunkReader();
  for (const j of Array.isArray(json) ? json : [json]) for (const e of read(j)) c.push(e);
  return c.result().answer;
}

module.exports = { writeRequest, readAnswer, streamReader, cleanSchema, toGeminiSchema, toolParameters, SKIP_SIGNATURE };
