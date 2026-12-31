'use strict';

// Keeps an interactive Claude Code session going across limits, without changing how
// Claude Code works. It relies only on documented Claude Code features:
//
//   - The StopFailure hook tells claude-nonstop the moment a turn stops on a usage limit
//     or a used-up key (https://code.claude.com/docs/en/hooks#stopfailure).
//   - claude-nonstop then looks for the next line with usage left: your next account,
//     then your API keys. If there is one, it reopens the same conversation on it with
//     `claude --resume <session> "Continue where you left off."`, so the work carries on
//     by itself and it stays the same chat, with the same history.
//   - With nothing else left on a claude.ai account, Claude Code's own automatic continue
//     waits in the open session and picks the task up again when the limit resets
//     (autoContinueAtUsageLimit, on by default). On API keys, which Claude Code doesn't
//     wait for, claude-nonstop waits instead and reopens the conversation as soon as an
//     account or a key has usage again.
//   - A turn that ended because of the connection isn't a limit: the conversation stays on its
//     line, and once the service can be reached again it reopens there and carries on. Once for
//     each failure (see `reconnect`).
//   - In Automatic mode, a session that ended up on API keys goes back to an account higher
//     in your order once it has usage again: at the end of a turn, so nothing is cut off,
//     the same conversation reopens there. A line you plugged the cable into stays put.
//
// The hooks run in the background and only append one line to a file this process reads.

const fs = require('fs');
const path = require('path');
const paths = require('./paths');
const config = require('./config');
const vault = require('./vault');
const keys = require('./keys');
const relay = require('./relay');
const accounts = require('./accounts');
const state = require('./state');
const claude = require('./claude');
const link = require('./link');
const providers = require('./providers');
const { log, ensureHome, readJson } = require('./files');
const { watchFile } = require('./watch');

const CONTINUE_PROMPT = 'Continue where you left off.';
// Claude Code's names for the failures worth a look. An API key without credit comes as
// 'unknown' (seen with Claude Code 2.1.332 and 2.1.358), a lost connection as 'server_error'.
const FAILURES = 'rate_limit|billing_error|authentication_failed|oauth_org_not_allowed|account_on_hold|invalid_request|server_error|unknown';

const say = (message) => process.stderr.write(`claude-nonstop: ${message}\n`);
const shellQuote = (s) => (process.platform === 'win32' ? `"${s}"` : `'${String(s).replace(/'/g, `'\\''`)}'`);

// ---------------------------------------------------------------- the hook

// `claude-nonstop hook`: run by Claude Code. Appends the event to the supervisor's file
// and prints nothing (UserPromptSubmit output would otherwise reach Claude).
async function hook() {
  let input = '';
  for await (const chunk of process.stdin) input += chunk;
  const file = process.env.CLAUDE_NONSTOP_EVENTS;
  if (!file) return 0;
  try {
    const data = JSON.parse(input);
    const entry = {
      event: data.hook_event_name,
      session: data.session_id || null,
      error: data.error || null,
      // What went wrong, in Claude Code's words. A turn that went well has nothing here: its
      // reply is nobody else's business.
      message: data.hook_event_name === 'StopFailure' ? [data.last_assistant_message, data.error_details].filter(Boolean).join(' · ').slice(0, 500) : '',
      // What the session runs with now, which may differ from its start flags: a mode
      // changed with Shift+Tab, and (read from the transcript) a model changed with /model.
      mode: data.permission_mode || null,
      transcript: data.transcript_path || null,
      at: Date.now(),
    };
    fs.appendFileSync(file, `${JSON.stringify(entry)}\n`);
  } catch {}
  return 0;
}

// The events the notch shows (live.js), sent straight to the gateway by Claude Code itself: no
// process is started for them, and Claude Code waits about a millisecond for each. Each with
// the first Claude Code version that knows it: an older one stops at every start to complain
// about a setting it doesn't know (seen with 2.1.332 and Interrupt).
const LIVE_EVENTS = {
  UserPromptSubmit: claude.MIN_VERSION,
  PreToolUse: claude.MIN_VERSION,
  PermissionRequest: claude.MIN_VERSION,
  PostToolBatch: claude.MIN_VERSION,
  Stop: claude.MIN_VERSION,
  Interrupt: [2, 1, 335],
  StopFailure: claude.MIN_VERSION,
  SessionEnd: claude.MIN_VERSION,
};

// Why this session's events can't be sent to the gateway that way, or null when they can.
// Without a gateway to answer, or where the person's settings allow only certain addresses,
// Claude Code would show a "hook failed" note at every tool call.
function liveHooksOff(cfg, { cwd = process.cwd() } = {}) {
  const url = `http://127.0.0.1:${cfg.port}/hook`;
  const main = accounts.mainConfigDir();
  const managed = process.platform === 'win32' ? 'C:\\Program Files\\ClaudeCode' : process.platform === 'darwin' ? '/Library/Application Support/ClaudeCode' : '/etc/claude-code';
  const files = [path.join(main, 'settings.json'), path.join(main, 'settings.local.json'), path.join(cwd, '.claude', 'settings.json'), path.join(cwd, '.claude', 'settings.local.json'), path.join(managed, 'managed-settings.json')];
  const all = files.map((f) => readJson(f, null)).filter((j) => j && typeof j === 'object');
  const lists = (name) => all.map((j) => j[name]).filter(Array.isArray);
  // "http://127.0.0.1:*" and the like: a * stands for anything.
  const matches = (pattern, value) => new RegExp(`^${String(pattern).split('*').map((x) => x.replace(/[.+?^${}()|[\]\\]/g, '\\$&')).join('.*')}$`).test(value);
  const urls = lists('allowedHttpHookUrls');
  if (urls.length && !urls.flat().some((u) => matches(u, url))) return `your Claude Code settings allow web hooks only to certain addresses (allowedHttpHookUrls). Add ${url} there`;
  const vars = lists('httpHookAllowedEnvVars');
  if (vars.length && !HOOK_VARS.every((v) => vars.flat().includes(v))) return `your Claude Code settings allow only certain variables in web hooks (httpHookAllowedEnvVars). Add ${HOOK_VARS.join(' and ')} there`;
  const boxed = all.some((j) => j.sandbox && j.sandbox.enabled);
  const domains = all.flatMap((j) => (j.sandbox && j.sandbox.network && j.sandbox.network.allowedDomains) || []);
  if (boxed && !domains.some((d) => matches(d, '127.0.0.1'))) return "your Claude Code sandbox doesn't allow 127.0.0.1. Add it to sandbox.network.allowedDomains";
  return null;
}

const HOOK_VARS = ['CLAUDE_NONSTOP_HOOK_TOKEN', 'CLAUDE_NONSTOP_PID'];
function liveHook(cfg) {
  // Never `onFailure: "block"`: nothing about the notch may ever stop Claude.
  return { type: 'http', url: `http://127.0.0.1:${cfg.port}/hook`, timeout: 2, headers: { Authorization: 'Bearer $CLAUDE_NONSTOP_HOOK_TOKEN', 'X-Session-Pid': '$CLAUDE_NONSTOP_PID' }, allowedEnvVars: HOOK_VARS };
}

function hookSettings(cfg = null, version = null) {
  const run = { type: 'command', command: `${shellQuote(process.execPath)} ${shellQuote(paths.APP_SCRIPT)} hook`, async: true, timeout: 30 };
  const hooks = {
    SessionStart: [{ hooks: [run] }],
    UserPromptSubmit: [{ hooks: [run] }],
    Stop: [{ hooks: [run] }],
    StopFailure: [{ matcher: FAILURES, hooks: [run] }],
  };
  // With `cfg`, the notch's events as well: those this version of Claude Code knows.
  if (cfg && version) for (const [event, since] of Object.entries(LIVE_EVENTS)) if (claude.atLeast(version, since)) hooks[event] = [...(hooks[event] || []), { hooks: [liveHook(cfg)] }];
  return hooks;
}

// ---------------------------------------------------------------- arguments

// Claude Code flags that take a value, so the value isn't mistaken for a prompt.
const VALUE_FLAGS = new Set([
  '--agent', '--agents', '--append-subagent-system-prompt', '--append-subagent-system-prompt-file', '--append-system-prompt',
  '--append-system-prompt-file', '--channels', '--dangerously-load-development-channels', '--effort', '--fallback-model',
  '--from-pr', '--input-format', '--json-schema', '--max-budget-usd', '--max-turns', '--model', '--name', '-n', '--output-format',
  '--permission-mode', '--permission-prompt-tool', '--plugin-url', '--session-id', '--setting-sources', '--settings',
  '--system-prompt', '--system-prompt-file', '--system-prompt-snapshot', '--teammate-mode',
]);
// Flags that take every value up to the next flag.
const LIST_FLAGS = new Set(['--add-dir', '--allowedTools', '--allowed-tools', '--disallowedTools', '--disallowed-tools', '--betas', '--tools', '--mcp-config', '--plugin-dir']);
// Flags with an optional value.
const OPTIONAL_FLAGS = new Set(['--resume', '-r', '--debug', '--worktree', '-w', '--remote-control', '--rc']);
// Flags that pick a conversation; reopening replaces them with --resume <session>.
const CONVERSATION_FLAGS = new Set(['--resume', '-r', '--continue', '-c', '--session-id', '--fork-session', '--from-pr', '--teleport']);

// Splits Claude Code's arguments into flags (kept, with their values) and positional words
// (the prompt).
function parseArgs(args) {
  const flags = [];
  const words = [];
  for (let i = 0; i < args.length; i++) {
    const a = args[i];
    if (a === '--') { words.push(...args.slice(i + 1)); break; }
    if (!a.startsWith('-') || a === '-') { words.push(a); continue; }
    const [name] = a.split('=');
    const group = [a];
    if (!a.includes('=')) {
      if (VALUE_FLAGS.has(name) && i + 1 < args.length) group.push(args[++i]);
      else if (LIST_FLAGS.has(name)) while (i + 1 < args.length && !args[i + 1].startsWith('-')) group.push(args[++i]);
      else if (OPTIONAL_FLAGS.has(name) && i + 1 < args.length && !args[i + 1].startsWith('-')) group.push(args[++i]);
    }
    flags.push({ name, group });
  }
  return { flags, words };
}

// The arguments that reopen this session's conversation, and ask Claude to carry on unless
// `prompt` is null (the turn had finished, so there's nothing to carry on with).
// `keep` carries the session's model and permission mode as they were when it stopped, so
// the conversation reopens on the next line exactly as you left it, not on that account's
// defaults.
const MODES = new Set(['default', 'acceptEdits', 'plan', 'auto', 'bypassPermissions', 'dontAsk']);
function resumeArgs(args, session, prompt = CONTINUE_PROMPT, keep = {}) {
  const replaced = new Set([...(keep.model ? ['--model'] : []), ...(keep.mode && MODES.has(keep.mode) ? ['--permission-mode'] : [])]);
  const kept = parseArgs(args).flags.filter((f) => !CONVERSATION_FLAGS.has(f.name) && !replaced.has(f.name)).flatMap((f) => f.group);
  if (keep.model) kept.push('--model', keep.model);
  if (keep.mode && MODES.has(keep.mode)) kept.push('--permission-mode', keep.mode);
  return [...kept, '--resume', session, ...(prompt ? [prompt] : [])];
}

// Adds our settings (the hooks, and the key helper when used) to any --settings the user
// passed, so neither is lost.
function withSettings(args, extra) {
  const { flags, words } = parseArgs(args);
  let merged = { ...extra };
  const rest = [];
  for (const f of flags) {
    if (f.name !== '--settings') { rest.push(...f.group); continue; }
    const raw = f.group[0].includes('=') ? f.group[0].slice(f.group[0].indexOf('=') + 1) : f.group[1];
    let theirs = {};
    try { theirs = JSON.parse(raw.trim().startsWith('{') ? raw : fs.readFileSync(raw, 'utf8')); } catch {}
    const hooks = { ...(theirs.hooks || {}) };
    for (const [event, entries] of Object.entries(extra.hooks || {})) hooks[event] = [...(hooks[event] || []), ...entries];
    merged = { ...theirs, ...extra, hooks };
  }
  return ['--settings', JSON.stringify(merged), ...rest, ...words];
}

// Interactive sessions in a terminal are supervised; `claude -p` and piped runs aren't.
function supervisable(args) {
  if (parseArgs(args).flags.some((f) => f.name === '-p' || f.name === '--print')) return false;
  if (process.env.CLAUDE_NONSTOP_SUPERVISE) return process.env.CLAUDE_NONSTOP_SUPERVISE === '1';
  return Boolean(process.stdin.isTTY && process.stdout.isTTY);
}

// ---------------------------------------------------------------- lines

const describe = (line) => {
  if (line.kind === 'account') return line.account.label;
  if (line.keys.length === 1) return `API key "${line.keys[0].label}"`;
  return `your API keys ${line.keys.map((k) => `"${k.label}"`).join(', ')}`;
};

// Two lines are the same if they're the same account, or groups sharing a key.
const sameLine = (a, b) =>
  a.kind === b.kind && (a.kind === 'account' ? a.account.id === b.account.id : a.keys.some((k) => b.keys.some((x) => x.id === k.id)));

function recentlyLimited(account, cfg) {
  const aside = accounts.setAside(account, cfg);
  return Boolean(aside && aside.kind === 'limit');
}

// A group's keys that are still in use and not waiting out a cooldown. The gateway marks a
// key used up the moment it fails.
function freshKeys(group, cfg) {
  const ids = new Set(group.keys.map((k) => k.id));
  return relay.keyOrder(cfg, vault.load().keys).filter((k) => ids.has(k.id) && !state.isCoolingDown(k.id, cfg.cooldownMinutes));
}

// The next line with usage, in your relay order, other than the one that just stopped.
// `liveKeyCheck` tests keys for real instead of trusting their cooldowns, and then also
// counts the stopped group of keys once one of them works again.
async function findNext(line, { cfg, bin, mode, liveKeyCheck = false }) {
  const candidates = relay
    .groups(cfg, vault.load().keys)
    .filter((g) => !sameLine(g, line) && (g.kind === 'account' ? mode !== 'api' : mode !== 'sub'));
  const probes = await Promise.all(candidates.map((g) => (g.kind === 'account' && !recentlyLimited(g.account, cfg) ? accounts.probe(g.account, bin) : null)));
  for (const [i, g] of candidates.entries()) {
    if (g.kind === 'account') {
      if (probes[i] && probes[i].ok) return g;
      continue;
    }
    const fresh = freshKeys(g, cfg);
    if (fresh.length && (!liveKeyCheck || (await keys.pick(fresh, cfg)))) return g;
  }
  if (line.kind === 'keys' && liveKeyCheck) {
    const fresh = freshKeys(line, cfg);
    if (fresh.length && (await keys.pick(fresh, cfg))) return { kind: 'keys', keys: fresh };
  }
  return null;
}

// For a session on API keys: the first account above them in your order that has usage
// again. Automatic mode only; with the cable plugged in, your pick stays put. Read fresh
// each time, so plugging the cable in or out mid-session counts.
async function higherAccount(line, { bin, mode }) {
  const cfg = config.load();
  if (line.kind !== 'keys' || cfg.pinned || mode === 'api') return null;
  const groups = relay.groups(cfg, vault.load().keys);
  const here = groups.findIndex((g) => sameLine(g, line));
  for (const g of groups.slice(0, Math.max(here, 0))) {
    if (g.kind !== 'account' || recentlyLimited(g.account, cfg)) continue;
    if ((await accounts.probe(g.account, bin)).ok) return g;
  }
  return null;
}

// What Claude Code and our gateway say when a turn ended because of the connection, a reply cut
// off partway included (https://code.claude.com/docs/en/errors#the-response-above-may-be-incomplete).
const CONNECTION_TEXT = /mid-response|before a response was produced|stopped arriving|part of the response never arrived|no internet connection|can't reach \w+ right now|secure connection/i;
const lostConnection = (event) => CONNECTION_TEXT.test(event.message) || link.isConnectionText(event.message);

// The addresses a session on this line needs: Anthropic for a Claude account (through the
// proxy Claude Code is set to use, if any), and the gateway and the line's service otherwise.
function neededFor(line, cfg) {
  const service = (item) => {
    const p = providers.of(item);
    if (p.id === 'anthropic') return cfg.upstream;
    if (p.id === 'openai') return line.kind === 'account' ? p.chatgptUpstream(cfg) : p.upstream(cfg);
    return line.kind === 'account' ? require('./google-auth').codeAssist() : p.upstream(cfg);
  };
  const origin = (url) => new URL(url).origin;
  if (line.kind === 'account' && !accounts.notClaude(line.account)) {
    const proxy = process.env.https_proxy || process.env.HTTPS_PROXY || process.env.http_proxy || process.env.HTTP_PROXY;
    try {
      return [origin(proxy || cfg.upstream)];
    } catch {
      return [origin(cfg.upstream)];
    }
  }
  return [`http://127.0.0.1:${cfg.port}`, ...new Set((line.kind === 'account' ? [line.account] : line.keys).map((i) => origin(service(i))))];
}

// The addresses to wait for before a session on this line could work: none when it could now.
// The gateway is needed only by lines that go through it (keys work without it too, through
// Claude Code's key helper), and with several services any one of them will do.
async function missing(line, cfg) {
  const [first, ...services] = neededFor(line, cfg);
  if ((!services.length || line.kind === 'account') && !(await link.check(first)).ok) return [first];
  if (!services.length) return [];
  return (await Promise.all(services.map((o) => link.check(o)))).some((r) => r.ok) ? [] : services;
}

// Whether the stopped turn really ran out of usage, and not, say, hit a passing rate limit or
// lost the connection. Resolves why, or null when the line is fine or there's no telling.
async function confirmLimit(line, event, { cfg, bin }) {
  if (line.kind === 'account') {
    const r = await accounts.probe(line.account, bin);
    if (r.ok) return null;
    if (['limit', 'blocked', 'signed-out'].includes(r.kind)) return r.reason;
    // The check itself didn't work out. The turn's own message still counts, if it's clear.
    if (r.kind === 'other' && accounts.isLimitReason(event.message)) return event.message;
    log(`session: ${line.account.label}: the check says nothing about its usage (${r.reason})`);
    return null;
  }
  // Without the gateway nothing marks a key used up as it fails, so test what's left.
  const fresh = freshKeys(line, cfg);
  if (fresh.length && (await keys.pick(fresh, cfg))) return null;
  return `${line.keys.length > 1 ? 'every one of its keys is' : 'it is'} used up`;
}

// ---------------------------------------------------------------- one session

function eventsReader(file) {
  let offset = 0;
  return () => {
    try {
      const size = fs.statSync(file).size;
      if (size <= offset) return [];
      const fd = fs.openSync(file, 'r');
      const buf = Buffer.alloc(size - offset);
      fs.readSync(fd, buf, 0, buf.length, offset);
      fs.closeSync(fd);
      offset = size;
      return buf.toString('utf8').split('\n').filter(Boolean).map((l) => { try { return JSON.parse(l); } catch { return null; } }).filter(Boolean);
    } catch {
      return [];
    }
  };
}

// The model the conversation's last answer came from, read from the end of its transcript.
function transcriptModel(file) {
  try {
    const size = fs.statSync(file).size;
    const len = Math.min(size, 512 * 1024);
    const fd = fs.openSync(file, 'r');
    const buf = Buffer.alloc(len);
    fs.readSync(fd, buf, 0, len, size - len);
    fs.closeSync(fd);
    const lines = buf.toString('utf8').split('\n');
    for (let i = lines.length - 1; i >= 0; i--) {
      if (!lines[i].includes('"assistant"')) continue;
      try {
        const j = JSON.parse(lines[i]);
        const m = j && j.type === 'assistant' && j.message && j.message.model;
        if (m && /^[\w.:\[\]-]+$/.test(m) && m !== '<synthetic>') return m;
      } catch {}
    }
  } catch {}
  return null;
}

// Runs Claude Code once. Resolves { code } when it exits by itself, or { next, session,
// why } after stopping it to move the conversation to another line, or to reopen it on the same
// one after the connection was lost (`reconnected`).
function runOnce(bin, args, env, ctx) {
  return new Promise((resolve) => {
    let started;
    try {
      started = claude.spawnInteractive(bin, args, env);
    } catch (err) {
      say(`could not start Claude Code: ${err.message}`);
      resolve({ code: 1 });
      return;
    }
    const read = eventsReader(ctx.events);
    let session = null;
    let mode = null;
    let transcript = null;
    let pending = null;
    let busy = false;
    let again = false;
    let moving = false;
    let gone = false;
    let timer = null;
    // Look again every 2 minutes at first, then every 5 (tests shorten it).
    const recheckDelay = () => Number(process.env.CLAUDE_NONSTOP_RECHECK_MS) || (Date.now() - pending.at < 10 * 60000 ? 2 : 5) * 60000;
    // On API keys, an account higher in your order that has usage again. Looked for while a
    // turn runs, every 5 minutes at most (tests shorten it), and moved to when the turn ends.
    // Between turns nothing could move, so nothing is looked for.
    let upgrade = null;
    let lookedAt = Date.now();
    let looking = false;
    const lookEvery = () => Number(process.env.CLAUDE_NONSTOP_UPGRADE_MS) || 5 * 60000;
    async function lookUp() {
      if (ctx.line.kind !== 'keys' || looking || Date.now() - lookedAt < lookEvery()) return;
      looking = true;
      lookedAt = Date.now();
      try {
        const found = await higherAccount(ctx.line, ctx);
        if (!moving && !gone) upgrade = found;
      } catch (err) {
        log(`session: looking for an account with usage failed: ${err.message}`);
      }
      looking = false;
    }

    // Waiting for the connection ends when you type, quit, or another failure takes its place.
    let waiting = null;
    const stopWaiting = () => {
      if (waiting) waiting.abort();
      waiting = null;
    };

    // The turn ended because of the connection. Once everything it needs can be reached again,
    // the same conversation reopens on the same line and carries on. Once for each failure: if
    // the reopened turn fails too, it's done again only when the connection was seen to be lost
    // and come back, so a service that keeps breaking off never makes a loop.
    async function reconnect() {
      const failure = pending;
      let away = await missing(ctx.line, ctx.cfg);
      const wasAway = away.length > 0;
      if (pending !== failure || moving || gone) return;
      if (!away.length && ctx.reconnects.sinceTurn > 0) {
        log('session: the connection works and the turn failed again; leaving the conversation as it is');
        pending = null;
        return;
      }
      log(`session: ${describe(ctx.line)}: the turn ended because of the connection${away.length ? '; waiting for it to come back' : ''}`);
      while (away.length) {
        const stop = new AbortController();
        waiting = stop;
        const how = await link.hold({ origins: away, ms: Infinity, signal: stop.signal });
        if (how === 'gone' || pending !== failure || moving || gone) return;
        away = await missing(ctx.line, ctx.cfg);
      }
      if (pending !== failure || moving || gone) return;
      ctx.reconnects.sinceTurn += 1;
      await move(ctx.line, { reconnected: wasAway ? 'back' : 'cut off' });
    }

    async function recover() {
      if (busy || !pending || moving) return;
      busy = true;
      try {
        if (!pending.why && (lostConnection(pending) || (await missing(ctx.line, ctx.cfg)).length)) {
          if (pending) await reconnect();
          return;
        }
        if (!pending) return;
        if (pending.why && (await missing(ctx.line, ctx.cfg)).length) {
          // Offline while waiting for usage: no line can be judged, so nothing moves.
          timer = setTimeout(recover, recheckDelay());
          return;
        }
        if (!pending.why) {
          // First look: confirm it's a real limit, and find where to go, at the same time.
          const [why, next] = await Promise.all([confirmLimit(ctx.line, pending, ctx), findNext(ctx.line, ctx)]);
          if (!pending) return;
          if (!why) { pending = null; return; }
          pending.why = why;
          log(`session: ${describe(ctx.line)} stopped (${why})`);
          if (next) return move(next);
        } else {
          const next = await findNext(ctx.line, { ...ctx, liveKeyCheck: ctx.line.kind === 'keys' });
          if (!pending) return;
          if (next) return move(next);
        }
        timer = setTimeout(recover, recheckDelay());
      } catch (err) {
        log(`session: recovery failed: ${err.message}`);
      } finally {
        busy = false;
        // Another failure came in meanwhile: look at that one now.
        if (again) {
          again = false;
          recover();
        }
      }
    }

    async function move(next, { up = false, reconnected = false } = {}) {
      // If you quit Claude Code while the next line was being found, leave it closed.
      if (!session || gone) return;
      moving = true;
      reader.close();
      clearTimeout(timer);
      stopWaiting();
      await claude.stopInteractive(started);
      resolve({ next, session, why: up || reconnected ? null : pending.why, up, reconnected, keep: { mode, model: transcript ? transcriptModel(transcript) : null } });
    }

    const heard = () => {
      for (const e of read()) {
        if (e.session) session = e.session;
        if (e.mode) mode = e.mode;
        if (e.transcript) transcript = e.transcript;
        if (e.event === 'UserPromptSubmit' || e.event === 'Stop') {
          // You typed, Claude Code's own automatic continue ran, or a turn finished: the
          // session is moving again, so there's nothing to recover.
          pending = null;
          clearTimeout(timer);
          stopWaiting();
          if (e.event === 'Stop') ctx.reconnects.sinceTurn = 0;
          else lookUp();
          // A turn just ended, so nothing is cut off: go back up if an account has usage again.
          if (e.event === 'Stop' && upgrade && !moving && !config.load().pinned) move(upgrade, { up: true });
        } else if (e.event === 'StopFailure') {
          pending = { at: e.at, error: e.error, message: e.message || '', why: null };
          clearTimeout(timer);
          stopWaiting();
          if (busy) again = true;
          else recover();
        }
      }
    };
    // The hooks write to this file. It's read when it changes, and once in case something was
    // written before the watch began.
    const reader = watchFile(ctx.events, heard);
    heard();

    started.exited.then((code) => {
      gone = true;
      stopWaiting();
      if (moving) return;
      reader.close();
      clearTimeout(timer);
      resolve({ code });
    });
  });
}

// ---------------------------------------------------------------- the loop

// Runs Claude Code on `line`, moving the conversation along the relay as lines run out.
// `prepare(line)` returns { env, settings } for a line, or null if it can't be used.
async function run({ bin, args, cfg, mode, line, prepare }) {
  ensureHome();
  const dir = path.join(paths.HOME, 'run');
  fs.mkdirSync(dir, { recursive: true });
  const events = path.join(dir, `${process.pid}.jsonl`);
  fs.writeFileSync(events, '');
  const moves = [];
  const reconnects = { sinceTurn: 0 };
  let runArgs = args;
  try {
    for (;;) {
      const prepared = await prepare(line);
      if (!prepared) return 1;
      const watched = !liveHooksOff(cfg) && (await require('./launch').gatewayRunning(cfg));
      const version = watched ? await claude.knownVersion(bin) : null;
      const fullArgs = claude.withoutRootBypass(withSettings(runArgs, { ...(prepared.settings || {}), hooks: hookSettings(watched ? cfg : null, version) }));
      const env = { ...prepared.env, CLAUDE_NONSTOP_EVENTS: events, ...(watched ? { CLAUDE_NONSTOP_HOOK_TOKEN: vault.loadWithTokens().hookToken, CLAUDE_NONSTOP_PID: String(process.pid) } : {}) };
      // What happened before this start is dealt with: read again, an old failure would look new.
      fs.writeFileSync(events, '');
      const result = await runOnce(bin, fullArgs, env, { events, line, cfg, bin, mode, reconnects });
      if (!result.next) return result.code;
      moves.push(Date.now());
      if (moves.filter((t) => Date.now() - t < 10 * 60000).length > 6) {
        say(result.reconnected
          ? 'the connection keeps dropping, so this conversation is left where it is. When your internet is steady again, carry on with `claude --continue`.'
          : 'stopped moving this conversation, because every account and key keeps running out. See when they are back with `claude-nonstop status`, then carry on with `claude --continue`.');
        return 1;
      }
      if (result.reconnected) say(result.reconnected === 'back' ? 'the connection is back, so this conversation carries on.' : 'the last reply was cut off, so this conversation carries on.');
      else if (result.up) say(`${describe(result.next)} has usage again, so this conversation moves back to it.`);
      else {
        const kind = line.kind === 'account' ? accounts.kindOf(result.why) : 'limit';
        const what = kind === 'signed-out' ? 'is signed out (sign in again in `claude-nonstop ui`)' : kind === 'blocked' ? "can't be used right now" : 'reached its limit';
        say(`${describe(line)} ${what}, so this conversation continues on ${describe(result.next)}.`);
      }
      log(result.reconnected ? `session: reopening ${result.session} on ${describe(line)} after the connection was lost` : `session: moving ${result.session} from ${describe(line)} to ${describe(result.next)}${result.up ? ' (back up)' : ''}`);
      line = result.next;
      runArgs = resumeArgs(args, result.session, result.up ? null : CONTINUE_PROMPT, result.keep || {});
      if (result.keep && (result.keep.model || result.keep.mode)) log(`session: keeping ${[result.keep.model && `model ${result.keep.model}`, result.keep.mode && `permission mode ${result.keep.mode}`].filter(Boolean).join(' and ')}`);
    }
  } finally {
    fs.rmSync(events, { force: true });
  }
}

module.exports = { liveHooksOff, LIVE_EVENTS, confirmLimit, lostConnection, neededFor, transcriptModel, run, hook, supervisable, resumeArgs, withSettings, parseArgs, hookSettings, findNext, CONTINUE_PROMPT };
