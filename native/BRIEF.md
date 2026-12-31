# The brief

The message that started this work, word for word. Read it and `native/PROGRESS.md` before continuing.

---

Complete all the work described in this repository's native/ folder, from start to finish, plus the connection work in Part 1 below. Do it in this session without asking me anything.

HOW TO WORK

- Don't ask questions and don't wait for approval of plans. Where a spec or CLAUDE.md says "ask me", "show me" or "stop", decide yourself, write the decision and the reason in native/DECISIONS.md, and carry on.
- You may change any architecture decision in native/spec if the current code gives you a better way. Read the code first and fit in with how it is built. Update the spec when you do.
- These can't change: no feature is lost, the looks match native/design/screens, nothing polls in the background, the Node side has no dependencies, and secrets and prompts are never logged or stored.
- First save this whole message as native/BRIEF.md, and add a line to CLAUDE.md saying to read it. Keep native/PROGRESS.md up to date with what is done, what is next and what is untested. After any context compaction, read both before continuing.
- Work on a branch called native-app. Commit after each finished part, with tests passing. Don't push, tag, publish or release.
- If something is blocked, write down why, finish everything that doesn't depend on it, then come back to it.
- Prove things by running them. Never mark something done that you haven't tested, and say plainly what you couldn't test.

IMPORTANT: DON'T CUT YOUR OWN CONNECTION

You are probably running through my installed claude-nonstop gateway on port 43117. Never stop, restart, update or reconfigure it, and never write to my real ~/.claude-nonstop or ~/.claude. For every test, use a temporary CLAUDE_NONSTOP_HOME, CLAUDE_CONFIG_DIR, HOME and USERPROFILE, and a different port. Don't change startup entries, PATH, the hosts file or trusted certificates on this PC.

PART 1: CONNECTION PROBLEMS AND HONEST MESSAGES (do this first, in its own commits)

The problem: when I lose my internet, the VS Code extension tells me the API is out of credits. This is confirmed. With the upstream unreachable, POST /v1/messages returns 402 billing_error, "no subscription account has usage left and no API key has credit right now".

Causes found in the code at commit a64a8bf:
- src/gateway.js:1207 answers 402 billing_error whenever no line answered, whatever the reason. src/gateway.js:1265 does the same for token counting.
- src/gateway.js:1196 sends the "exhausted" event in that case too, so src/ui/index.html (around 2498 and 2562) says "Every API key is used up".
- src/supervise.js, confirmLimit (around 218), treats any failed account check as a real limit. Being offline can move a conversation to another line and record a limit that never happened.
- When renewing a sign-in fails because of the network, the gateway records "sign-in refused", so a good account is set aside after the connection is back.
- src/providers.js:71 and 133 and src/classify.js:12 call 401 and 403 "used-up", so an invalid key is shown as "Out of credit".
- forward() in src/gateway.js has no connection timeout.
- pipe() in src/gateway.js never tells the client when the upstream connection dies partway through a reply. In a test, the client had heard nothing after 15 seconds.

1A. Keep Claude going through a disconnect
- When no line can be reached, hold the request instead of failing it. Keep trying to connect: quickly at first, then every 5 seconds. Send the request the moment the connection is back. Retrying while a request waits is allowed. Retrying when nothing waits is not.
- Behind a custom gateway, Claude Code gives up after 5 minutes without response headers. So hold for at most 4 minutes, then answer with a retryable 503. Claude Code retries by itself up to 10 times, and each retry is held again. Check the current numbers at https://code.claude.com/docs/en/network-config and https://code.claude.com/docs/en/errors.
- Codex, Cursor and the Claude desktop app have their own limits. Look them up or test them, and choose a safe hold for each.
- Stop holding at once if the client goes away. Let all waiting requests share one connection check. Try the other lines before deciding that nothing can be reached.
- Add a connection timeout of about 10 seconds, and drop old kept-alive sockets after a failure, so waking from sleep or changing Wi-Fi recovers quickly.
- If the connection dies partway through a reply, close the client's connection right away so that Claude Code can recover. Never send a normal ending for a reply that was cut off. Never resend a request by yourself once part of its reply has been passed on.
- If a turn still ends because of the connection, a terminal session under src/supervise.js continues the same conversation once the connection is back. Only once per failure, and never in a loop.
- For VS Code: after a reply was cut off, test whether a Stop hook can tell Claude to continue. Use it only if it works reliably, at most once per cut-off.
- Being offline must never mark an account or key as limited, refused, signed out or out of credit, and must never move a conversation to another line.

1B. Say what really happened
Give every failed line a cause, and choose the reply from the causes. If any line failed because of the connection, the answer is about the connection, not about billing.

- No internet: "No internet connection. claude-nonstop will send this again when you're back online."
- Only one service unreachable: "Can't reach Anthropic right now, though your internet works."
- The service answers with a server error: "Anthropic is having problems (error 529). This is not your account."
- Every account at its limit: "Main account is at its limit until 3:50 PM. Work is back at 7:00 PM." Use real names and times.
- A key without credit: "Backup key has no credit left. Add credit in the Anthropic Console."
- A key not accepted: "Anthropic didn't accept Backup key. It may have been deleted or replaced."
- Signed out: "Side projects is signed out. Sign in again in claude-nonstop."
- Everything paused or nothing added: say that, and where to fix it.
- Mixed causes: one short line for each, the most useful first.

Rules for messages:
- Use billing_error only when an API key is truly out of credit.
- Run the real Claude Code against a fake upstream, look at what it shows for each status and error type, and choose the ones that show our text. Do the same with the VS Code extension if you can.
- src/supervise.js must still move to the next line at a real limit.
- Go through every message the user can see: gateway, terminal, web page, activity list, notifications, hooks and the desktop advice. Each must say what happened, whether it fixes itself, and what to do if it doesn't. Remove technical text such as "ENOTFOUND" or "upstream" from them, and keep it in the log.
- Don't repeat a message while nothing has changed. Show one when the connection is lost and one when it is back.
- In the notch and widget, no internet is not red. Turn the icon and rings grey and still, and say "No internet. Waiting to reconnect." in the panel.

1C. Tests for Part 1
Cover: address not found, connection refused, connection that never answers, connection lost before the reply, partway through text, and partway through a tool call; back after 5 seconds, 3 minutes and 6 minutes; the client leaving while it waits; ten requests waiting at once; an expired sign-in while offline; one service down while another works; every account at its limit; a key without credit; an invalid key; and mixed causes. Check the status, the message, the saved state and that no conversation moved.

Save the final behaviour as native/spec/connection.md.

PART 2: THE TEN STEPS

Do every step in native/PROMPTS.md in order, reading the specs each one names. Use its "Done when" lines as your checks. Where the "You check" lines can be automated, test them yourself.

- Steps 1 to 6 on this PC, tested for real, with screenshots compared to native/design/screens.
- Step 7: test installing, updating and removing in temporary folders only.
- Step 8: build it switched off. If waking takes longer than 300 ms, keep it off and write down the numbers.
- Steps 9 and 10: write the macOS and Linux code and make CI build it on both. You can't test it on this PC, so list exactly what a person must check there.

If a resource limit can't be met, keep the limit, get as close as you can, and record the measured number.

BEFORE YOU FINISH

Run every test. Read the whole diff once as a strict reviewer and fix what you find. Go through native/spec again, line by line, and finish anything missing.

Then report briefly: what works, measured CPU and memory against the limits, what you changed in the architecture and why, what is untested, and the exact commands for me to try this version on my PC and to go back to the old one.
