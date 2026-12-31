'use strict';

// What Claude is doing right now, for the notch and the widget: thinking, working, waiting for
// you, at its limit, without a connection, or idle. native/spec/live-state.md has the whole
// design. It's worked out here, in one place, from two sources:
//
//   hooks    Claude Code sessions that `claude-nonstop` started send their events to POST /hook
//            (see hookSettings in supervise.js).
//   traffic  Everything else (VS Code, Codex, the Claude desktop app, Cursor) is seen by its
//            requests: one under way is thinking, and after one that called a tool it's working,
//            until the next request.
//
// A hook's body holds prompts, commands and whole tool outputs. Only the fields named in
// `fromHook` are read, they're kept in memory, and nothing of it is logged or written to disk.
//
// Nothing here runs on a repeating timer. A session whose terminal is gone is noticed when
// something else happens or when somebody asks.

const path = require('path');
const config = require('./config');
const events = require('./events');
const link = require('./link');
const relay = require('./relay');
const state = require('./state');
const accounts = require('./accounts');
const causes = require('./causes');

// Highest first: the notch shows the highest state of any session.
const ORDER = ['needs', 'offline', 'limit', 'working', 'thinking', 'idle'];
// Of a hook's body, this much is read. The fields we need come first in it.
const HEAD = 256 * 1024;
// A session that said nothing for this long isn't thinking or working any more. Claude Code
// before 2.1.335 doesn't tell when you stop a turn (its idle_prompt note doesn't come then
// either), and a client may simply be gone.
const QUIET_MS = 10 * 60000;
// A session seen only by its requests is forgotten this long after its last one.
const FORGET_MS = 30 * 60000;

const sessions = new Map(); // id -> { id, name, state, detail, at, pid, via, asks, reads, flights }
let exhausted = false; // every line was out the last time one was needed

// ---------------------------------------------------------------- telling whoever watches

const watchers = new Set();
const changed = () => {
  for (const w of watchers) w();
};

function set(s, next) {
  const before = `${s.state}|${s.detail}|${s.name}`;
  Object.assign(s, next);
  if (`${s.state}|${s.detail}|${s.name}` === before) return;
  s.at = Date.now();
  arm(s);
  changed();
}

// One timer for the moment a busy session would count as quiet. Not repeated.
function arm(s) {
  clearTimeout(s.quiet);
  s.quiet = null;
  if (s.state !== 'thinking' && s.state !== 'working') return;
  s.quiet = setTimeout(() => {
    if (s.flights) arm(s);
    else set(s, { state: 'idle', detail: null });
  }, QUIET_MS);
  s.quiet.unref();
}

function forget(s) {
  clearTimeout(s.quiet);
  if (sessions.delete(s.id)) changed();
}

const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch (err) {
    return err.code === 'EPERM';
  }
};

// Drops sessions whose terminal is gone, and quiet ones that were only seen by their requests.
function prune() {
  for (const s of [...sessions.values()]) {
    if (s.pid ? !alive(s.pid) : !s.flights && Date.now() - s.at > FORGET_MS) forget(s);
  }
}

// ---------------------------------------------------------------- hooks

const text = (v, max = 200) => (typeof v === 'string' ? v.slice(0, max) : '');
const clip = (s) => (s.length > 32 ? `${s.slice(0, 31).trimEnd()}…` : s);
const base = (p) => text(p, 1000).split(/[\\/]/).filter(Boolean).pop() || '';

// "Running npm test": the program, and one plain word after it. Anything that could carry more
// than that (a value, a flag, an address, something that looks like a key) is left out.
const WORD = /^[\w./:-]+$/;
const PLAIN = /^[a-z][a-z._:/-]{0,19}$/i;
function command(line, verb = 'Running') {
  const [program, second] = text(line, 400).trim().split(/\s+/);
  if (!program || !WORD.test(program) || program.length > 60 || /\d{4}/.test(program)) return `${verb} a command`;
  const name = base(program).replace(/\.(exe|cmd|bat)$/i, '');
  if (!name) return `${verb} a command`;
  const next = second && WORD.test(second) ? base(second) : '';
  return clip(`${verb} ${name}${next && (PLAIN.test(next) || /^[\w-]{1,20}\.[a-z]{1,4}$/i.test(next)) && !/\d{3}/.test(next) ? ` ${next}` : ''}`);
}

const EDITS = new Set(['Edit', 'MultiEdit', 'Write', 'NotebookEdit']);
const SEARCHES = new Set(['Grep', 'Glob', 'LS', 'ToolSearch', 'LSP']);
const HELPERS = new Set(['Task', 'Agent', 'Workflow']);
const PLANS = new Set(['TodoWrite', 'TaskCreate', 'TaskUpdate', 'TaskList', 'TaskGet', 'EnterPlanMode']);

function toolDetail(tool, input, s) {
  const file = base(input.file_path || input.notebook_path);
  if (EDITS.has(tool)) return clip(file ? `Editing ${file}` : 'Editing a file');
  if (tool === 'Read') return s.reads > 1 ? `Reading ${s.reads} files` : clip(file ? `Reading ${file}` : 'Reading a file');
  if (tool === 'Bash' || tool === 'PowerShell') return command(input.command);
  if (SEARCHES.has(tool)) return 'Searching';
  if (tool === 'WebSearch') return 'Searching the web';
  if (tool === 'WebFetch') return 'Reading a web page';
  if (HELPERS.has(tool)) return 'Working with a helper';
  if (PLANS.has(tool)) return 'Planning';
  const mcp = /^mcp__([\w-]+?)__/.exec(tool);
  return mcp ? clip(`Using ${mcp[1].replace(/_/g, ' ')}`) : 'Working';
}

// The fields that matter, out of a hook's body. A short one is read as JSON; of a long one (a
// tool's whole output, say) only the start is looked at.
const FIELDS = ['hook_event_name', 'session_id', 'cwd', 'tool_name', 'error', 'source'];
function readBody(head, whole) {
  if (whole) {
    try {
      const j = JSON.parse(head);
      const out = {};
      for (const f of FIELDS) out[f] = text(j[f], 1000);
      const i = j.tool_input && typeof j.tool_input === 'object' ? j.tool_input : {};
      out.input = { file_path: text(i.file_path, 1000), notebook_path: text(i.notebook_path, 1000), command: text(i.command, 400) };
      return out;
    } catch {
      return null;
    }
  }
  const find = (name) => {
    const m = new RegExp(`"${name}"\\s*:\\s*("(?:[^"\\\\]|\\\\.){0,1000}")`).exec(head);
    try {
      return m ? JSON.parse(m[1]) : '';
    } catch {
      return '';
    }
  };
  const out = { input: { file_path: find('file_path'), notebook_path: '', command: '' } };
  for (const f of FIELDS) out[f] = find(f);
  return out;
}

// One event of a Claude Code session. `pid` is its terminal's claude-nonstop process.
function fromHook(e, pid) {
  if (!e || !e.session_id || !e.hook_event_name) return;
  prune();
  const id = e.session_id.slice(0, 80);
  const event = e.hook_event_name;
  let s = sessions.get(id);
  if (event === 'SessionEnd') {
    if (s) forget(s);
    return;
  }
  if (!s || s.via !== 'hook') {
    if (s) clearTimeout(s.quiet);
    s = { id, name: 'Session', state: 'idle', detail: null, at: Date.now(), pid: null, reads: 0, flights: 0, ...(s || {}), via: 'hook' };
    sessions.set(id, s);
  }
  s.pid = pid || s.pid;
  const name = clip(base(e.cwd)) || s.name;
  const to = (state2, detail = null, asks = null) => {
    s.asks = asks;
    set(s, { name, state: state2, detail });
  };
  if (event !== 'PreToolUse') s.reads = 0;
  switch (event) {
    case 'UserPromptSubmit':
    case 'PostToolBatch':
      return to('thinking');
    case 'PreToolUse':
      if (e.tool_name === 'AskUserQuestion') return to('needs', 'Has a question for you', 'question');
      if (e.tool_name === 'ExitPlanMode') return to('needs', 'Has a plan for you', 'question');
      s.reads = e.tool_name === 'Read' ? s.reads + 1 : 0;
      return to('working', toolDetail(e.tool_name, e.input, s));
    case 'PermissionRequest':
      // Remembered for the moment it's approved, which Claude Code doesn't tell (see `answered`).
      s.then = toolDetail(e.tool_name, e.input, s);
      return to('needs', EDITS.has(e.tool_name) ? clip(`May it edit ${base(e.input.file_path) || 'a file'}?`) : /^(Bash|PowerShell)$/.test(e.tool_name) ? clip(`${command(e.input.command, 'May it run')}?`) : 'Needs your permission', 'permission');
    case 'Stop':
    case 'Interrupt':
      return to('idle');
    case 'StopFailure':
      return failed(s, e.error, to);
    default:
  }
}

// A turn that ended with an error. Red only when no line is left; while another one can take
// over, the conversation is on its way there.
function failed(s, error, to) {
  if (error === 'rate_limit' || error === 'billing_error' || error === 'unknown') {
    const next = upNext();
    if (error !== 'unknown') return next ? to('thinking', clip(`Moving to ${next.name}`)) : to('limit', 'At its limit');
  }
  if (error === 'authentication_failed') return to('needs', 'Sign in again', 'sign-in');
  if (error === 'server_error') {
    // Often the connection, for a session that doesn't go through the gateway: worth one look.
    const upstream = new URL(config.load().upstream).origin;
    link.check(upstream).then(({ ok, error: why }) => (ok ? null : link.lost([upstream], 'Anthropic', why))).catch(() => {});
    return to('idle', 'Its last reply broke off');
  }
  return to('idle', 'Stopped with an error');
}

// The person answered a permission prompt: the notch saw its terminal in front for a while.
function answered(id) {
  const s = sessions.get(id);
  if (!s || s.state !== 'needs' || s.asks !== 'permission') return false;
  s.asks = null;
  set(s, { state: 'working', detail: s.then || 'Working' });
  return true;
}

// POST /hook. Answered as soon as the event has arrived, before anything is done with it:
// Claude Code waits for the answer on every tool call.
function hook(req, res) {
  const pid = Number(req.headers['x-session-pid']);
  const chunks = [];
  let kept = 0;
  let size = 0;
  req.on('data', (chunk) => {
    size += chunk.length;
    if (kept >= HEAD) return;
    chunks.push(chunk);
    kept += chunk.length;
  });
  req.on('error', () => {});
  req.on('end', () => {
    res.writeHead(204);
    res.end();
    const head = Buffer.concat(chunks).toString('utf8');
    setImmediate(() => {
      try {
        fromHook(readBody(head, size === kept), Number.isInteger(pid) && pid > 0 ? pid : null);
      } catch (err) {
        // The error's name only: its message could quote the body.
        require('./files').log(`live: couldn't read a hook event (${err.name})`);
      }
    });
  });
}

// ---------------------------------------------------------------- traffic

// What a client is called when all we have is its requests.
function clientName(req, client) {
  const agent = String(req.headers['user-agent'] || '');
  if (/claude-vscode/i.test(agent)) return 'VS Code';
  if (/claude-jetbrains/i.test(agent)) return 'JetBrains';
  if (/claude-desktop|Electron/i.test(agent)) return 'Claude app';
  if (/claude-cli|claude-code/i.test(agent)) return 'Claude Code';
  if (client === 'codex') return 'Codex';
  if (/cursor/i.test(agent)) return 'Cursor';
  return client === 'openai' ? 'Another tool' : 'Claude app';
}

// A reply that ends by calling a tool: its client runs it now, and comes back with the result.
// Only this is looked for in a reply that passes through.
const CALLS = ['"stop_reason":"tool_use"', '"finish_reason":"tool_calls"', '"type":"function_call"', '"type":"custom_tool_call"', '"type":"local_shell_call"'];
const LONGEST = Math.max(...CALLS.map((c) => c.length));

// One request of a client: returns { chunk, tool, end } for the gateway to report how it goes.
// `main` is false for the small requests a client makes on the side (a title, a summary).
function flight(req, { client, main }) {
  const nothing = { chunk() {}, tool() {}, end() {} };
  if (!main) return nothing;
  const given = String(req.headers['x-claude-code-session-id'] || req.headers.session_id || '').slice(0, 80);
  const known = sessions.get(given);
  // Its hooks say more than its requests could, except when you stop a turn: before 2.1.335
  // all there is to see of that is the request being dropped.
  if (known && known.via === 'hook') return { ...nothing, end: ({ left: dropped = false } = {}) => dropped && known.state === 'thinking' && set(known, { state: 'idle', detail: null }) };
  prune();
  const name = clientName(req, client);
  const id = given || `client:${name}`;
  let s = sessions.get(id);
  if (!s) {
    s = { id, name, state: 'idle', detail: null, at: Date.now(), pid: null, via: 'traffic', reads: 0, flights: 0 };
    sessions.set(id, s);
  }
  s.flights += 1;
  set(s, { name, state: 'thinking', detail: null });
  let tool = false;
  let tail = '';
  let over = false;
  return {
    chunk(buf) {
      if (tool) return;
      const now = tail + buf.toString('latin1');
      tool = CALLS.some((c) => now.includes(c));
      tail = now.slice(-LONGEST);
    },
    tool() {
      tool = true;
    },
    end({ ok = true } = {}) {
      if (over) return;
      over = true;
      s.flights = Math.max(0, s.flights - 1);
      if (s.via !== 'traffic' || s.flights) return;
      set(s, ok && tool ? { state: 'working', detail: 'Using a tool' } : { state: 'idle', detail: null });
    },
  };
}

// ---------------------------------------------------------------- the snapshot

// A usage window as what is left of it. One that has reset since is full again.
function left(w, now) {
  if (!w || typeof w.pct !== 'number') return { left: null, resetsAt: null };
  if (w.resetsAt && w.resetsAt <= now) return { left: 100, resetsAt: null };
  return { left: 100 - w.pct, resetsAt: w.resetsAt || null };
}

let context = null; // the gateway's settings and vault, re-read when they change

function lines(now = Date.now()) {
  const { cfg, vault } = context.current();
  const s = state.load();
  const inUse = (s.inUse || {}).line || null;
  const all = relay.active(cfg, vault.keys);
  const usable = new Set(all.map((l) => relay.lineId(l.type, l.item.id)));
  const list = relay.lines(cfg, vault.keys).map(({ type, item }) => {
    const id = relay.lineId(type, item.id);
    const check = type === 'account' ? s.accounts[item.id] : s.keys[item.id];
    const problem = type === 'account' || state.isCoolingDown(item.id, cfg.cooldownMinutes) ? causes.problem(type, item, check) : null;
    const usage = type === 'account' ? s.usage[item.id] || {} : {};
    const session = left(usage.session, now);
    const week = left(usage.week, now);
    let status = 'ready';
    if (!usable.has(id)) status = 'off';
    else if (problem && problem.kind === 'signed-out') status = 'signin';
    else if (problem && problem.kind !== 'other') status = 'out';
    const backAt = problem && problem.kind === 'limit' ? problem.until || accounts.limitEnds(item, '', now) : null;
    return {
      id,
      name: item.label,
      kind: type,
      status,
      sessionLeft: status === 'out' && type === 'account' && session.left === null ? 0 : session.left,
      weekLeft: week.left,
      sessionResetsAt: session.resetsAt,
      weekResetsAt: week.resetsAt,
      backAt,
      // In one short line, when something is wrong with it.
      problem: status === 'ready' || status === 'off' ? null : problem.text,
      at: Math.max((check && check.at) || 0, usage.at || 0) || null,
    };
  });
  // The line in use, then the one after it: the first in the order that can answer.
  const order = all.map((l) => list.find((x) => x.id === relay.lineId(l.type, l.item.id)));
  const ready = order.filter((l) => l.status === 'ready');
  const current = ready.find((l) => l.id === inUse) || ready[0] || order.find((l) => l.id === inUse) || order[0] || null;
  if (current && current.status === 'ready') current.status = 'active';
  const next = order.find((l) => l !== current && l.status === 'ready') || null;
  return { list, current, next, automatic: !cfg.pinned, cfg };
}

const upNext = () => {
  try {
    return lines().next;
  } catch {
    return null;
  }
};

function snapshot(now = Date.now()) {
  prune();
  const l = lines(now);
  const connection = link.status();
  const usable = l.list.some((x) => x.status === 'active' || x.status === 'ready');
  if (usable) exhausted = false;
  const shown = [...sessions.values()].map((s) => {
    // A session at its limit is only that while nothing can take over.
    const moving = s.state === 'limit' && usable;
    return { id: s.id, name: s.name, state: moving ? 'thinking' : s.state, detail: moving ? clip(`Moving to ${(l.next || l.current).name}`) : s.detail, at: s.at, pid: s.pid };
  });
  const rank = (st) => ORDER.indexOf(st);
  shown.sort((a, b) => rank(a.state) - rank(b.state) || b.at - a.at);
  let top = shown.length ? shown[0].state : 'idle';
  if (exhausted && rank(top) > rank('limit')) top = 'limit';
  if (!connection.ok && rank(top) > rank('offline')) top = 'offline';
  const checked = Math.max(0, ...l.list.map((x) => x.at || 0));
  return {
    v: 1,
    state: top,
    line: l.current ? l.current.id : null,
    automatic: l.automatic,
    next: l.next ? l.next.id : null,
    checkedAt: checked || null,
    checking: require('./checks').checking().length > 0,
    connection: connection.ok ? { ok: true } : { ok: false, kind: connection.kind, service: connection.service, text: connection.kind === 'service' ? `Can't reach ${connection.service}. Waiting to reconnect.` : 'No internet. Waiting to reconnect.' },
    sessions: shown,
    lines: l.list.map(({ at, kind, ...x }) => ({ ...x, key: kind === 'key' })),
    settings: { notch: l.cfg.notch, widget: l.cfg.widget },
  };
}

// ---------------------------------------------------------------- the live stream

// Calls `send` with the snapshot now, and again each time it really changes: at most 4 times a
// second, the latest one each time. Returns a function that stops it.
const EVERY_MS = 250;
function watch(send) {
  let last = '';
  let at = 0;
  let timer = null;
  const push = () => {
    timer = null;
    let next;
    try {
      next = JSON.stringify(snapshot());
    } catch (err) {
      require('./files').log(`live: ${err.message}`);
      return;
    }
    if (next === last) return;
    last = next;
    at = Date.now();
    send(next);
  };
  const poke = () => {
    if (!timer) timer = setTimeout(push, Math.max(0, EVERY_MS - (Date.now() - at)));
  };
  push();
  watchers.add(poke);
  return () => {
    clearTimeout(timer);
    watchers.delete(poke);
  };
}

let started = false;
function start(ctx) {
  context = ctx;
  if (started) return;
  started = true;
  // Anything the gateway says may change what's shown: a request that went out, a check, usage
  // numbers, the connection, the cable.
  events.bus.on('event', (e) => {
    if (e.type === 'exhausted') exhausted = true;
    if (e.type === 'request' && e.status < 400) exhausted = false;
    changed();
  });
}

// Whether a session is open or at work. The gateway doesn't sleep then. One that was only seen by
// its requests counts while it's at work: nobody knows whether it's still open, and it's quiet.
const open = () => (prune(), [...sessions.values()].some((s) => s.pid || s.flights || s.state !== 'idle'));

module.exports = { open, start, hook, flight, answered, snapshot, watch, changed, fromHook, readBody, command, ORDER, HEAD, clear: () => { for (const s of [...sessions.values()]) forget(s); exhausted = false; } };
