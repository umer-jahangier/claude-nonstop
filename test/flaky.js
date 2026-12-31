'use strict';

// A stand-in for a service whose connection can fail in every way a real one does. `mode` says
// how, and can change while requests wait:
//   ok        answers
//   down      nothing listens: connections are refused
//   silent    takes the connection and the request, and never answers
//   reset     takes the request, then drops the connection without an answer
//   headers   starts an answer, then drops the connection before any of it
//   text      drops the connection partway through a text
//   tool      drops the connection partway through a tool call
//   whole     drops the connection partway through a whole (not streamed) answer
//   status    answers with `status` and `body`
// `once` (a number) goes back to 'ok' after that many requests.

const http = require('http');

const ev = (type, body = {}) => `event: ${type}\ndata: ${JSON.stringify({ type, ...body })}\n\n`;
const start = (model) => ev('message_start', { message: { id: 'msg_flaky', type: 'message', role: 'assistant', model, content: [], stop_reason: null, usage: { input_tokens: 5, output_tokens: 1 } } });
const text = (t, i = 0) => ev('content_block_start', { index: i, content_block: { type: 'text', text: '' } }) + ev('content_block_delta', { index: i, delta: { type: 'text_delta', text: t } });
const end = ev('message_delta', { delta: { stop_reason: 'end_turn' }, usage: { output_tokens: 3 } }) + ev('message_stop');

async function startFlaky() {
  const svc = { mode: 'ok', once: 0, status: 529, body: null, headers: {}, requests: [], port: 0 };
  const sockets = new Set();
  let server = null;
  const answer = (req, res, body) => {
    let json = {};
    try {
      json = JSON.parse(body);
    } catch {}
    svc.requests.push({ url: req.url, at: Date.now(), headers: req.headers, json, key: req.headers['x-api-key'] || '', bearer: String(req.headers.authorization || '').replace(/^Bearer /i, '') });
    const mode = svc.mode;
    if (svc.once && --svc.once === 0) svc.mode = 'ok';
    const drop = () => res.socket.destroy();
    if (mode === 'silent') return;
    if (mode === 'reset') return drop();
    if (mode === 'status') {
      const out = typeof svc.body === 'string' ? svc.body : JSON.stringify(svc.body || { type: 'error', error: { type: 'overloaded_error', message: 'Overloaded' } });
      res.writeHead(svc.status, { 'content-type': typeof svc.body === 'string' ? 'text/html' : 'application/json', ...svc.headers });
      return res.end(out);
    }
    if (!json.stream || req.url.includes('count_tokens')) {
      const out = JSON.stringify({ id: 'msg_flaky', type: 'message', role: 'assistant', model: json.model, content: [{ type: 'text', text: 'the whole answer' }], stop_reason: 'end_turn', usage: { input_tokens: 5, output_tokens: 3 } });
      res.writeHead(200, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(out) });
      if (mode !== 'whole') return res.end(out);
      res.write(out.slice(0, 40));
      return setTimeout(drop, 20);
    }
    res.writeHead(200, { 'content-type': 'text/event-stream' });
    if (mode === 'headers') {
      res.flushHeaders();
      return setTimeout(drop, 20);
    }
    if (mode === 'text' || mode === 'tool') {
      res.write(start(json.model) + text('The first half of'));
      if (mode === 'tool') res.write(ev('content_block_stop', { index: 0 }) + ev('content_block_start', { index: 1, content_block: { type: 'tool_use', id: 'toolu_1', name: 'Bash', input: {} } }) + ev('content_block_delta', { index: 1, delta: { type: 'input_json_delta', partial_json: '{"command":"rm -r' } }));
      return setTimeout(drop, 30);
    }
    res.end(start(json.model) + text('All of it.') + ev('content_block_stop', { index: 0 }) + end);
  };
  const listen = () =>
    new Promise((resolve) => {
      server = http.createServer((req, res) => {
        const chunks = [];
        req.on('data', (c) => chunks.push(c));
        req.on('end', () => answer(req, res, Buffer.concat(chunks).toString('utf8')));
        req.on('error', () => {});
      });
      server.on('connection', (s) => {
        sockets.add(s);
        s.on('close', () => sockets.delete(s));
        s.on('error', () => {});
      });
      server.listen(svc.port, '127.0.0.1', () => {
        svc.port = server.address().port;
        resolve();
      });
    });
  const stop = () =>
    new Promise((resolve) => {
      if (!server) return resolve();
      const s = server;
      server = null;
      for (const x of sockets) x.destroy();
      s.close(resolve);
    });
  await listen();
  return Object.assign(svc, {
    url: `http://127.0.0.1:${svc.port}`,
    // The connection goes away, with every open one, and comes back at the same address.
    down: async () => {
      await stop();
      svc.mode = 'down';
    },
    up: async (mode = 'ok') => {
      svc.mode = mode;
      if (!server) await listen();
    },
    set: (mode, extra = {}) => Object.assign(svc, { mode, once: 0, body: null, headers: {} }, extra),
    connections: () => sockets.size,
    close: stop,
  });
}

module.exports = { startFlaky };
