# Connection problems and honest messages

What happens when a service can't be reached, and how every failure is said. The code is in `src/link.js` (what can be reached, and waiting), `src/transport.js` (requests to the services), `src/causes.js` (why a line failed, and the words) and `src/gateway.js` (the walk over the lines). Tests: `test/connection.test.js` and `test/reconnect.test.js`, with `test/flaky.js` as the service that breaks.

## The rules

1. Being offline never marks an account or key as limited, refused, signed out or out of credit.
2. Being offline never moves a conversation to another line.
3. If any line failed because of the connection, the answer is about the connection.
4. `billing_error` is only for an API key that is truly out of credit.
5. A reply that was cut off is never finished, and never sent again by the gateway once part of it was passed on.
6. Nothing is checked while nothing waits.

## Waiting

When no line can be reached, the request is held. While at least one request waits, the services it needs are checked after 0.25, 0.5, 1, 2 and 3 s, then every 5 s. All waiting requests share one check. The moment a service answers, the requests that need it go out. After 10 minutes (only a terminal session waits that long) it's every 30 s.

| Client | Held for | Why |
|---|---|---|
| Claude Code, and the Claude desktop app's sessions | 4 min | It gives up after 5 minutes without an answer behind a custom gateway, and sends the request again up to 10 times |
| Codex | 4 min | `stream_idle_timeout_ms`, 5 minutes, covers the wait for an answer too. It sends 5xx again |
| Cursor and other OpenAI-format tools | 90 s | They often come through a tunnel, and those give up after about 100 s |
| The desktop app's connection test (not streamed, not Claude Code) | 30 s | Somebody is looking at it |
| Token counting | not held | Claude Code estimates the count by itself |

Then the answer is a 503 with `retry-after: 1`. Claude Code sends it again and it's held again, so a session survives about 45 minutes offline without help.

Checked on December 29, 2026 at https://code.claude.com/docs/en/network-config, https://code.claude.com/docs/en/errors and in Codex's source (`codex-rs/codex-api/src/endpoint/session.rs`, `codex-rs/model-provider-info/src/lib.rs`).

- The client leaving ends the wait at once.
- Other lines are tried first. A line on a service that was just found unreachable isn't tried. Before a request goes to a different service, the first one is checked once more: if it's back, the request stays with it. So a connection that only blinks never moves anything.
- An expired sign-in isn't renewed while its service can't be reached. Several requests that need the same renewal share it.

## Noticing a dead connection

| Problem | Noticed after |
|---|---|
| Can't be opened (address, route, TLS) | 10 s at most |
| Kept from before sleep or a network change | At once: a kept connection is reused for 30 s at most, by the clock, and all idle ones are closed after any failure |
| Its network is gone (Wi-Fi off, cable out) | 5 s: this computer no longer has the address it was made from |
| Silent death, no packet says so | About 20 s, by TCP keep-alive |
| The service took a streaming request and never answers | 3 minutes, plus 1 s for each 32 KB sent, as Claude Code does on a direct connection |

## A reply that breaks off

- **Before anything was passed on:** the gateway sends the request again, on the same line. A reply isn't started towards the client before there's something to pass on.
- **After:** the client's connection is closed right away, without the end of the reply. This holds for translated replies too, and for the Google bridge.
- **VS Code and the Agent SDK:** nothing more is needed. Claude Code itself tells Claude "Your response above was cut off mid-stream. Resume directly from where it stops" and carries on (seen with 2.1.358, the extension's own program). A Stop hook that also asked to continue made it continue twice and showed "stop hook problem". So there is none.
- **A terminal session:** Claude Code ends the turn with `StopFailure`, `server_error`. `Stop` doesn't fire. `src/supervise.js` waits until the service can be reached, then reopens the same conversation on the same line with "Continue where you left off."
  - Once for each failure. If the reopened turn fails too, it's done again only when the connection was seen to be lost and come back.
  - Typing something, or quitting, ends the wait.
  - At most 6 times in 10 minutes, together with moves between lines.

## Causes

Every line that fails gets one. The words are in `sentence()` in `src/causes.js`.

| Cause | Text |
|---|---|
| No internet | No internet connection. claude-nonstop will send this again when you're back online. |
| One service unreachable | Can't reach Anthropic right now, though your internet works. claude-nonstop keeps trying. |
| No secure connection | Can't make a secure connection to Anthropic. A Wi-Fi sign-in page, an antivirus or a proxy may be in the way. |
| A proxy or firewall answered | Something on your network stopped the request before it reached Anthropic. Check your VPN, proxy or firewall. |
| Server error | Anthropic is having problems (error 529). This is not your account. |
| Asked too often | Main account was asked too often just now. Trying again in 10 seconds. |
| Limit | Main account is at its limit until 3:50 PM. Work is back at 7:00 PM. |
| Signed out | Side projects is signed out. Sign in again in claude-nonstop. |
| No credit | Backup key has no credit left. Add credit in the Anthropic Console. |
| Spending limit | Backup key reached its spending limit. Raise the limit in the Anthropic Console. |
| Quota (Gemini keys) | Backup key used up its quota for now. It renews by itself, or turn on billing in Google AI Studio. |
| Key not accepted | Anthropic didn't accept Backup key. It may have been deleted or replaced. Add a new one in claude-nonstop. |
| Not allowed | Work can't be used: Anthropic doesn't allow it for this account (their words). Pause it in claude-nonstop, or ask whoever manages the account. |
| All paused | Every account and API key is paused. Turn one back on in claude-nonstop. |
| Nothing added | There's no account or API key to use yet. Add one in claude-nonstop. |

With several causes there is one line for each, in the order above. Limits share one line, soonest first. A key whose name doesn't contain "key" is called "The key Personal".

"No internet" and "one service" are told apart by connecting to Anthropic, OpenAI and Google at the same time. Nothing is sent. No network address on this computer means no internet.

When a limit ends comes from the service's own answer (`anthropic-ratelimit-unified-reset`, `resets_at`, `quotaResetTimeStamp`), then from Claude Code's words ("resets 3:45pm"), then from the usage numbers. A limit that has ended is not held against the account.

## Status codes

Chosen by running Claude Code 2.1.332 in a terminal and the VS Code extension's program (2.1.358) against each one.

| Status | For | What Claude Code does and shows |
|---|---|---|
| 503 `api_error` | Connection | Sends it again. From the third time the text shows beside the countdown. At the very end: "API Error: 503 (our text) This is a server-side issue, usually temporary…" |
| 5xx, as it came | Server error | The same |
| 429 `rate_limit_error`, `x-should-retry: false` | Every account at its limit | Doesn't send it again. "API Error: Request rejected (429) · (our text)" |
| 429 with `retry-after` | Asked too often | Waits and sends it again |
| 402 `billing_error` | A key without credit | "API Error: 402 (our text)". Hooks get the error as `unknown` |
| 424 `api_error` | Something to fix first: signed out, a key not accepted, all paused | "API Error: 424 (our text)", nothing added |

- 401 and 403 aren't used for lines: Claude Code puts "Failed to authenticate" before the text, and VS Code offers its own sign-in, which isn't the one that's missing.
- 408 is sent again like a 503 and shows our text with nothing after it. The brief asks for a 503, so that's what is used. See `native/DECISIONS.md`.
- Codex hides the text of a plain 429. With `type: usage_limit_reached` and `code: spend_limit_reached` it shows ours.

## Said once

- The activity list and a short notice say when the connection is lost, after 1.5 s, and when it's back. A shorter break isn't mentioned.
- "No account or key could answer" is said once, until a request goes through or the reason changes.
- Codes such as ENOTFOUND are only in `claude-nonstop.log`.
- `GET /api/state` has `connection`: `{ ok: true }`, or `{ ok: false, kind, service, since, text }`. Opening the page, or the notch's panel, checks once.
- In the notch and widget, no internet is grey and still, not red.
