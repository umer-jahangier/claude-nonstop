# Live state

What the notch shows comes from here. It is all in the gateway, as a new file `src/live.js`, with tests in `test/live.test.js`.

## States

Highest first. The notch shows the highest state of any session.

| State | Colour | Means |
|---|---|---|
| `needs` | White | Claude is waiting for the user's answer |
| `offline` | Grey, still | The services can't be reached. "No internet. Waiting to reconnect." |
| `limit` | Red | No line can answer: every account and key is out |
| `working` | Green | Claude is running a tool: editing, running a command, searching |
| `thinking` | Orange | Claude is reading, planning or writing a reply |
| `idle` | Blue | Nothing is running |

Red is not for one account running out. claude-nonstop moves to the next line by itself, so show `thinking` with the detail "Moving to Studio" while that happens, and red only when nothing is left (the `exhausted` event in `src/gateway.js`, or a supervised session that is waiting).

`offline` comes from `src/link.js` (`connection.md`). It's above everything but `needs`, because nothing else can go on without a connection, and it's never red: it passes by itself.

## Hooks

Reference: https://code.claude.com/docs/en/hooks. Read it before you start, because it changes often. As of December 29, 2026 every event below supports `http` hooks.

**An event may be used only from the version that knows it.** An older Claude Code stops at every start with a "settings problem" screen when it meets an event it doesn't know (seen with 2.1.332 and `Interrupt`). `LIVE_EVENTS` in `src/supervise.js` has the first version for each. `Interrupt` needs 2.1.335; the others were checked in 2.1.234, the oldest version claude-nonstop supports.

| Hook event | New state for that session |
|---|---|
| `UserPromptSubmit` | `thinking` |
| `PreToolUse` | `working`. For `AskUserQuestion` and `ExitPlanMode`: `needs` |
| `PermissionRequest` | `needs` |
| `PostToolBatch` | `thinking` |
| `Stop`, `Interrupt` | `idle`, and remember when |
| `StopFailure` | By `error`: `rate_limit` and `billing_error` follow the red rule above. `authentication_failed` is `needs`, "Sign in again". Anything else is `idle` with a short reason |
| `SessionEnd` | Remove the session |

Leave out `MessageDisplay`: it fires many times per reply. The cost of leaving it out is that writing a long text reply shows as thinking.

`SessionStart` doesn't support `http` hooks. The session appears with its first prompt instead, so nothing is needed for it.

### The hook itself

Add to `hookSettings()` in `src/supervise.js`, beside the four command hooks that are there. Those four stay as they are: the supervisor depends on them, and they run once per turn, not once per tool.

```json
{
  "type": "http",
  "url": "http://127.0.0.1:43117/hook",
  "timeout": 2,
  "headers": { "Authorization": "Bearer $CLAUDE_NONSTOP_HOOK_TOKEN", "X-Session-Pid": "$CLAUDE_NONSTOP_PID" },
  "allowedEnvVars": ["CLAUDE_NONSTOP_HOOK_TOKEN", "CLAUDE_NONSTOP_PID"]
}
```

- Use the port from settings, not a fixed number.
- Set both variables in the session's environment. The number is the supervisor's own process id, which lives in the same terminal. The hook token works only on `/hook`.
- Never set `onFailure: "block"`. A broken notch must never stop Claude.
- **Answer 204 with an empty body straight away, then do the work.** Claude Code waits for HTTP hooks, and any other body is treated as an error or a decision.
- If the hook can't connect, Claude Code prints a "hook failed" notice on each tool call. So add these hooks only when `/health` answers as the session starts.
- If the user's settings define `allowedHttpHookUrls`, our address must be in it. The same goes for `httpHookAllowedEnvVars`, and for `sandbox.network.allowedDomains` when the sandbox is on. If something is missing, skip the hooks and say so in `claude-nonstop status`.

### Tools without our hooks

VS Code, Cursor terminals, Codex and the desktop app don't start through `src/supervise.js`. They are seen by their requests (`flight()` in `src/live.js`):

- A request under way is `thinking`: Claude reads, plans or writes.
- A reply that ends by calling a tool means the client runs it now: `working`, until the next request.
- Any other end is `idle`.
- Only requests with tools count. A title or a summary on the side isn't Claude working.
- Sessions are told apart by `x-claude-code-session-id`, and named after the app ("VS Code"), because the folder isn't known.
- A session that also has hooks is shown once, by its hooks. Before 2.1.335 there is no hook for a turn you stop, so its dropped request says it.

A session that says nothing for 10 minutes counts as idle (a one-shot timer), and one seen only by requests is forgotten after 30.

### Privacy

A hook's body holds the prompt, the command and the full tool output. Take only what is listed here, keep it in memory, and drop the rest. Never log a body, and never write one to disk.

- Session name: the last folder of `cwd`.
- Detail: `Editing router.js`, `Running npm test`, `Reading 3 files`, `Searching`. For commands, show the program and at most one word after it, only if both match `^[\w./:-]+$`. Otherwise show `Running a command`. 32 characters at most. The second word must also be a plain word or a file name: `mysql -pSecret` and `echo sk-ant-…` would pass the pattern.
- Keep only the first 256 KB of a body, whatever its size: the fields needed come first in it. Read `hook_event_name`, `session_id`, `cwd`, `tool_name`, `error` and the detail above, nothing else.

### A gap to handle

No hook fires when the user approves a permission prompt. The next event is the tool finishing, so a long approved command would stay white the whole time. Until Claude Code offers an event for it: when the session's terminal is in front and has been for 5 seconds after the prompt appeared, treat it as answered and show `working`. The notch knows which window is in front and tells the gateway (`POST /api/answered`). Not solved in the hooks as of December 29, 2026: `PermissionDenied` is only for auto mode, and `PostToolUse` comes after the tool.

### Sessions that vanish

A closed terminal may never send `SessionEnd`. Drop a session when its process is gone. Check that when something else happens, or when a client asks, never on a timer.

## Endpoints

All need the notch token except `/hook`, which needs the hook token.

| Route | Does |
|---|---|
| `POST /hook` | Takes a hook event |
| `GET /api/notch` | The whole snapshot below |
| `GET /api/events?only=notch&ping=0` | Live stream: sends the snapshot at once, then again each time it really changes. At most 4 a second, latest wins |
| `PUT /api/pin`, `DELETE /api/pin` | Exist already. Pick a line, or go back to automatic |
| `POST /api/checks` | Exists already. Check everything now |
| `PATCH /api/settings` | Exists already. Add `notch` and `widget`, checked field by field |
| `POST /api/app-link` | A link for the app window that works once, for 30 seconds |
| `POST /api/answered` | `{ "session": id }`: its terminal was in front for 5 seconds after a permission prompt |
| `POST /api/look` | The panel was opened: numbers older than 5 minutes are read again |
| `POST /api/network` | The computer's network changed: look once whether the services can be reached |

## The snapshot

```json
{
  "v": 1,
  "state": "working",
  "line": "account:default",
  "automatic": true,
  "next": "account:studio",
  "checkedAt": 1798541834000,
  "checking": false,
  "connection": { "ok": true },
  "sessions": [
    { "id": "a1", "name": "api-server", "state": "working", "detail": "Editing router.js", "at": 1798541830000, "pid": 4120 }
  ],
  "lines": [
    { "id": "account:default", "name": "Main account", "status": "active", "sessionLeft": 81, "weekLeft": 84,
      "sessionResetsAt": 1798546200000, "weekResetsAt": 1799059020000, "backAt": null, "problem": null, "key": false }
  ],
  "settings": { "notch": {}, "widget": {} }
}
```

- `status` is `active`, `ready`, `out`, `signin` or `off`.
- `problem` is one plain sentence when a line can't be used (`src/causes.js`), and `key` says it's an API key.
- `connection` without `ok` has `kind` (`internet` or `service`), `service` and `text`, ready to show.
- A window that has reset since the numbers were read counts as full.
- **The design shows what is left. The saved numbers are what is used.** `left = 100 - usage.session.pct` (see `window()` in `src/usage.js`).
- An API key has no percentages: send `null`. ChatGPT and Gemini lines may have only some of the numbers.
- Send times, not text like "1 h 13 min". The notch works that out while its panel is open.
- Never send emails, tokens, masked keys or prompts.

## Settings

In `config.json`, with these defaults:

```json
{
  "notch": { "on": true, "edge": "top", "at": 0.5, "size": "icons", "numbers": false, "over": "shrink", "open": "hover", "hiddenUntil": null },
  "widget": { "on": false, "look": "duo", "numbers": false, "popUp": true, "click": "panel", "side": "right" }
}
```

`edge`: top, left, right, bottom. `size`: icons, thin. `over`: shrink, stay, hide. `open`: hover, click. `look`: duo (icon and ring), all (all accounts), one (one ring). `click`: panel, app. `widget.tray` (false by default) shows the plain tray icon instead of the widget.
