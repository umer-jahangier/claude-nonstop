'use strict';

// Lets the gateway sleep while nobody uses it (native/spec/sleeping-gateway.md). It only does so
// behind the notch program, which holds the addresses meanwhile, and starts it again when the
// first connection arrives or when something is due.
//
// The notch program starts it as `serve --behind` and talks to it over standard input and output,
// one line each:
//
//   to the gateway    {"key":"…","ports":[[43117,0],[443,1]],"why":"request"}   first of all
//                     rest      nothing is connected: sleep now
//                     stay      somebody just came
//                     yours     the addresses are free: take them yourself
//   from the gateway  ready <port> <port for https, or 0>
//                     rest?     nobody has used it for a while
//                     let go    the setting was switched off
//
// When standard input ends, the notch program is gone, and the gateway takes the addresses itself.

const fs = require('fs');
const path = require('path');
const paths = require('./paths');
const { writeJson, log } = require('./files');

const QUIET_MS = 10 * 60000;
// After waking for something that was due, there's nobody to wait for.
const QUIET_DUE_MS = 60000;
const WAKE = path.join(paths.HOME, 'wake.json');

// ---------------------------------------------------------------- the notch program

// The first line, read at once: without the key in it, nothing else can start.
function hello() {
  const one = Buffer.alloc(1);
  let text = '';
  try {
    while (text.length < 4096 && fs.readSync(0, one, 0, 1, null) === 1 && one[0] !== 10) text += one.toString('latin1');
    return JSON.parse(text);
  } catch {
    return {};
  }
}

const tell = (line) => {
  try {
    process.stdout.write(`${line}\n`);
  } catch {}
};

// Calls `on[line]` for each line from the notch program, and `on.end` once it's gone.
function listen(on) {
  let rest = '';
  let over = false;
  const end = () => {
    if (over) return;
    over = true;
    on.end();
  };
  process.stdout.on('error', () => {});
  process.stdin.setEncoding('latin1');
  process.stdin.on('data', (d) => {
    const lines = (rest + d).split('\n');
    rest = lines.pop().slice(-4096);
    for (const line of lines) if (on[line.trim()]) on[line.trim()]();
  });
  process.stdin.on('end', end);
  process.stdin.on('error', end);
}

// ---------------------------------------------------------------- when to sleep

// Why it can't sleep now, though nobody is connected. Null when it can.
function busy() {
  if (require('./ui').working()) return 'a job is running';
  if (require('./mcpauth').waiting()) return 'a connector is being signed in';
  if (require('./ssh').status().length) return 'an SSH tunnel is open';
  if (require('./live').open()) return 'a session is open';
  if (require('./link').waiting()) return 'requests are waiting for the connection';
  if (require('./checks').checking().length) return 'a line is being checked';
  if (require('./due').busy() || require('./native').status().installing) return 'something due is being done';
  return null;
}

const open = new Set();
const notCounted = new WeakSet();
let timer = null;
let lastAt = 0;
let quiet = 0;
let onQuiet = null;

function touched() {
  lastAt = Date.now();
  if (onQuiet && !timer) timer = setTimeout(look, quiet);
}

function look() {
  timer = null;
  // While something is connected there's nothing to do: its end starts the wait again.
  if (!onQuiet || open.size) return;
  const left = quiet - (Date.now() - lastAt);
  if (left > 0) timer = setTimeout(look, left + 20);
  else if (busy()) touched();
  else onQuiet();
}

function watch(server) {
  server.on('connection', (socket) => {
    open.add(socket);
    touched();
    socket.on('close', () => {
      open.delete(socket);
      if (!notCounted.has(socket)) touched();
    });
  });
}

// The notch's own stream is always there. It doesn't keep the gateway awake.
function dontCount(socket) {
  notCounted.add(socket);
  if (open.delete(socket)) touched();
}

function start({ why, whenQuiet }) {
  quiet = Number(process.env.CLAUDE_NONSTOP_QUIET_MS) || (why === 'due' ? QUIET_DUE_MS : QUIET_MS);
  onQuiet = whenQuiet;
  touched();
}
// Somebody uses it after all: from now on the normal wait counts.
function used() {
  if (quiet && !process.env.CLAUDE_NONSTOP_QUIET_MS) quiet = QUIET_MS;
  touched();
}
function stop() {
  onQuiet = null;
  clearTimeout(timer);
  timer = null;
}

// When to wake again, and why, for the notch program's one timer.
function writeWake() {
  const n = require('./due').next();
  if (n) writeJson(WAKE, n);
  else fs.rmSync(WAKE, { force: true });
  log(`rest: nothing to do; sleeping${n ? ` until ${new Date(n.at).toLocaleString()} (${n.why}), or until somebody needs it` : ''}`);
}

module.exports = { hello, tell, listen, watch, dontCount, start, used, stop, busy, writeWake, connections: () => open.size, WAKE };
