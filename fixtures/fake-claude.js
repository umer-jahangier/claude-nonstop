'use strict';

// A stand-in for the `claude` command, used by the tests. It records how it was
// started, answers the usage probe and `auth status`, and, like Claude Code, runs an
// apiKeyHelper from --settings through the system shell to get a key.

// As Claude Code says it, two hours from now. A fixed time would lie in the past for a while
// every day, and a limit that just ended is no limit any more.
function limitText() {
  const at = new Date(Date.now() + 2 * 3600000);
  const minutes = at.getMinutes() ? `:${String(at.getMinutes()).padStart(2, '0')}` : '';
  return `You've hit your session limit · resets ${at.getHours() % 12 || 12}${minutes}${at.getHours() < 12 ? 'am' : 'pm'}`;
}

const fs = require('fs');
const path = require('path');
const { execSync } = require('child_process');

const args = process.argv.slice(2);
const configDir = process.env.CLAUDE_CONFIG_DIR || '';
const account = configDir && configDir.includes(`${path.sep}profiles${path.sep}`) ? path.basename(configDir) : 'default';
// Accounts out of usage: from the environment, plus any that hit their limit mid-session
// (written to FAKE_CLAUDE_LIMITED_FILE, so later probes see it).
const limitedFile = process.env.FAKE_CLAUDE_LIMITED_FILE;
const limited = [
  ...(process.env.FAKE_CLAUDE_LIMITED || '').split(','),
  ...(limitedFile && fs.existsSync(limitedFile) ? fs.readFileSync(limitedFile, 'utf8').split('\n') : []),
].filter(Boolean);

function record(entry) {
  if (process.env.FAKE_CLAUDE_LOG) fs.appendFileSync(process.env.FAKE_CLAUDE_LOG, `${JSON.stringify(entry)}\n`);
}

// FAKE_CLAUDE_OFFLINE_FILE: while this file exists there is no connection, for checks as well.
const offlineFile = process.env.FAKE_CLAUDE_OFFLINE_FILE;
const offline = () => Boolean(offlineFile && fs.existsSync(offlineFile));
if (args.includes('-p') && offline()) {
  record({ kind: 'probe', account, offline: true });
  process.stdout.write(`${JSON.stringify({ type: 'result', is_error: true, result: "API Error: Can't reach the API server — check your internet or DNS (ENOTFOUND)" })}\n`);
  process.exit(1);
}

if (args.includes('-p')) {
  const isLimited = limited.includes(account) || limited.includes('all');
  record({ kind: 'probe', account });
  // Like Claude Code, running renews an expired sign-in (FAKE_CLAUDE_NO_RENEW: a refresh token that no longer works).
  const creds = path.join(configDir || path.join(require('os').homedir(), '.claude'), '.credentials.json');
  if (!process.env.FAKE_CLAUDE_NO_RENEW && fs.existsSync(creds)) {
    const c = JSON.parse(fs.readFileSync(creds, 'utf8'));
    if (c.claudeAiOauth && c.claudeAiOauth.expiresAt < Date.now() + 5 * 60000) {
      c.claudeAiOauth.expiresAt = Date.now() + 8 * 3600000;
      fs.writeFileSync(creds, JSON.stringify(c));
      record({ kind: 'renewed', account });
    }
  }
  process.stdout.write(
    `${JSON.stringify({ type: 'result', is_error: isLimited, result: isLimited ? limitText() : 'OK' })}\n`,
  );
  process.exit(isLimited ? 1 : 0);
}

if (args[0] === 'auth' && args[1] === 'status') {
  record({ kind: 'auth-status', account });
  // Pretty-printed across several lines, exactly like the real `claude auth status --json`.
  const signedOut = (process.env.FAKE_CLAUDE_SIGNED_OUT || '').split(',').includes(account);
  const status = signedOut
    ? { loggedIn: false, authMethod: 'none', apiProvider: 'firstParty' }
    : { loggedIn: true, authMethod: 'claude.ai', apiProvider: 'firstParty', email: `${account}@example.com` };
  process.stdout.write(`${JSON.stringify(status, null, 2)}\n`);
  process.exit(0);
}

const entry = {
  kind: 'session',
  account,
  args,
  env: {
    CLAUDE_CONFIG_DIR: process.env.CLAUDE_CONFIG_DIR || null,
    ANTHROPIC_BASE_URL: process.env.ANTHROPIC_BASE_URL || null,
    ANTHROPIC_AUTH_TOKEN: process.env.ANTHROPIC_AUTH_TOKEN ? 'set' : null,
    ANTHROPIC_API_KEY: process.env.ANTHROPIC_API_KEY ? 'set' : null,
    CLAUDE_CODE_API_KEY_HELPER_TTL_MS: process.env.CLAUDE_CODE_API_KEY_HELPER_TTL_MS || null,
  },
};
const settingsIndex = args.indexOf('--settings');
const settings = settingsIndex >= 0 ? JSON.parse(args[settingsIndex + 1]) : {};
if (settings.apiKeyHelper) {
  try {
    // Claude Code runs the helper through /bin/sh, or cmd.exe on Windows.
    entry.helperOutput = execSync(settings.apiKeyHelper, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
  } catch (err) {
    entry.helperError = String(err.stderr || err.message);
  }
}

// Hooks, run the way Claude Code runs them: through the shell, with JSON on stdin.
const resumeIndex = args.indexOf('--resume');
const sessionId = resumeIndex >= 0 ? args[resumeIndex + 1] : `session-${process.pid}`;
function fire(event, extra = {}) {
  for (const group of (settings.hooks && settings.hooks[event]) || []) {
    if (group.matcher && !group.matcher.split('|').includes(extra.error)) continue;
    for (const h of group.hooks) {
      const input = JSON.stringify({ session_id: sessionId, hook_event_name: event, cwd: process.cwd(), ...extra });
      try {
        execSync(h.command, { input, stdio: ['pipe', 'ignore', 'ignore'] });
      } catch {}
    }
  }
}
entry.session = sessionId;
record(entry);
fire('SessionStart');

// FAKE_CLAUDE_HIT_LIMIT lists accounts whose usage runs out during the session. Like
// Claude Code, the turn stops with StopFailure, then the session waits for the reset and
// continues on its own (FAKE_CLAUDE_WAIT_MS later), unless it's stopped first.
const hits = (process.env.FAKE_CLAUDE_HIT_LIMIT || '').split(',').filter(Boolean);
const onKeys = Boolean(entry.env.ANTHROPIC_AUTH_TOKEN || settings.apiKeyHelper);
// FAKE_CLAUDE_FAIL_TURNS: this many sessions in a row have their turn end with
// FAKE_CLAUDE_FAIL_TEXT, then sit there, as Claude Code does. FAKE_CLAUDE_FAIL_TYPES_MS: the
// person types something this much later. FAKE_CLAUDE_FAIL_OFFLINE: the turn ends only once the
// connection is gone.
const failFile = process.env.FAKE_CLAUDE_FAIL_FILE;
const failsLeft = failFile && fs.existsSync(failFile) ? Number(fs.readFileSync(failFile, 'utf8')) : 0;
if (failsLeft > 0) {
  fs.writeFileSync(failFile, String(failsLeft - 1));
  process.on('SIGTERM', () => process.exit(143));
  const end = () => {
    if (process.env.FAKE_CLAUDE_FAIL_OFFLINE && !offline()) return setTimeout(end, 50);
    fire('StopFailure', { error: process.env.FAKE_CLAUDE_FAIL_ERROR || 'server_error', last_assistant_message: process.env.FAKE_CLAUDE_FAIL_TEXT });
    record({ kind: 'failed', account, session: sessionId });
    if (process.env.FAKE_CLAUDE_FAIL_TYPES_MS) {
      setTimeout(() => {
        fire('UserPromptSubmit', { prompt: 'never mind' });
        record({ kind: 'typed', account, session: sessionId });
      }, Number(process.env.FAKE_CLAUDE_FAIL_TYPES_MS));
    }
    setTimeout(() => {
      record({ kind: 'left alone', account, session: sessionId });
      process.exit(0);
    }, Number(process.env.FAKE_CLAUDE_WAIT_MS || 4000));
  };
  setTimeout(end, 200);
} else if (hits.includes(onKeys ? 'keys' : account)) {
  // Keys running out are written as 'keys': the fake API then answers that its 'spent' key is used up.
  if (limitedFile) fs.appendFileSync(limitedFile, `${onKeys ? 'keys' : account}\n`);
  process.on('SIGTERM', () => {
    record({ kind: 'stopped', account, session: sessionId });
    process.exit(143);
  });
  setTimeout(() => {
    const error = onKeys ? 'billing_error' : 'rate_limit';
    fire('StopFailure', { error, last_assistant_message: error === 'rate_limit' ? limitText() : 'API Error: Your credit balance is too low' });
    setTimeout(() => {
      fire('UserPromptSubmit', { prompt: 'continue' });
      record({ kind: 'continued', account, session: sessionId });
      process.exit(0);
    }, Number(process.env.FAKE_CLAUDE_WAIT_MS || 4000));
  }, 200);
} else if ((process.env.FAKE_CLAUDE_TURNS_ON || '') === (onKeys ? 'keys' : account)) {
  // FAKE_CLAUDE_TURNS ordinary turns, FAKE_CLAUDE_TURN_MS apart: you type, Claude answers.
  process.on('SIGTERM', () => {
    record({ kind: 'stopped', account, session: sessionId });
    process.exit(143);
  });
  let left = Number(process.env.FAKE_CLAUDE_TURNS || 3);
  const turn = () => {
    fire('UserPromptSubmit', { prompt: 'next step' });
    fire('Stop');
    record({ kind: 'turn', account, session: sessionId });
    if (--left > 0) setTimeout(turn, Number(process.env.FAKE_CLAUDE_TURN_MS || 500));
    else process.exit(0);
  };
  setTimeout(turn, Number(process.env.FAKE_CLAUDE_TURN_MS || 500));
} else {
  if (args.includes('Continue where you left off.')) fire('UserPromptSubmit', { prompt: 'continue' });
  process.exit(Number(process.env.FAKE_CLAUDE_EXIT || 0));
}
