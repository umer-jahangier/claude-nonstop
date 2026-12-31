# The sleeping gateway

Step 8. The gateway is the largest thing in the background: 49 MB in the Linux test, against 2.7 MB for the test notch. This stops it while nobody uses it. It's a setting, "Sleep when nobody uses it" under Settings, General, and it's **off** until somebody turns it on.

The code: `src/rest.js` (when to sleep, and the lines both sides exchange), `src/due.js` (what has to be done, and when), `src/memory.js` (what's remembered), `arrange` and `takeOver` in `src/server.js`, and `native/gate/src/door.rs` (holding the addresses).

## How it works

The notch program holds the gateway's public addresses. When a connection arrives, it starts the gateway if needed and passes the bytes on both ways. When the gateway has been quiet for 10 minutes, it saves what it must and exits.

- **Passing bytes, not requests.** The notch program never reads or changes traffic, so HTTPS, streaming and everything else stay in the gateway.
- **The same on all three systems.** `launchd` and `systemd` could hold the addresses themselves, but Node can't take a socket from `launchd`, and two ways of doing it would have to be tested twice.
- `door.json` says which addresses to hold and what to start: `127.0.0.1` and `::1` on the main port, and 80, 443 and the SSH tunnel port where the gateway uses them today. Only addresses of this computer are ever taken.
- The gateway listens on two ports of its own, one for plain and one for encrypted connections, picked by the system. It still answers only to its public names and ports.
- While it starts, connections wait. Two at once start one gateway.
- **They agree on sleeping.** The gateway asks, and the notch program says yes only if nothing is connected, under the same lock that lets connections in. Nobody is ever let in halfway.
- If the notch program ends, the gateway's standard input ends, and it takes the addresses itself. If the notch program crashes while the gateway sleeps, Windows starts it again (`RegisterApplicationRestart`). Somebody ending it in the Task Manager while the gateway sleeps is the one gap: the next `claude`, `claude-nonstop ui` or login closes it.
- Switching it on hands the addresses over while the gateway runs. New connections are refused for a moment, up to about half a second, and the open ones are finished. Switching it off gives them back.
- After an update the notch program replaces itself when the gateway sleeps, because no connection is cut then.

## Starting fast on Windows

The vault key is unlocked by starting PowerShell (`dpapi()` in `src/keystore.js`), which was the slowest part by far. The notch program unlocks it itself with `CryptUnprotectData` and passes it to the gateway through its standard input. Never through the command line, the environment or a file. Without the notch program, it's still PowerShell.

A gateway that's woken up loads only what an answer needs, answers first, and does the rest afterwards. Node.js keeps its compiled code in `cache` in the claude-nonstop folder.

### Measured here (i5-10210U, Windows 11, Node.js 22)

| | With the charger, PC quiet | On battery, processor slowed to 40% |
|---|---|---|
| Node.js alone, doing nothing | 90 to 110 ms | 200 to 540 ms |
| The gateway as it is started today, until it answers | | 1,700 to 2,600 ms, of which 1,400 to 2,100 for the key |
| Woken up, until it's ready | 165 to 200 ms | 530 to 760 ms |
| A whole request that wakes it, answer included | 263 to 301 ms, up to 370 while other work is going on | 640 to 1,050 ms |

The limit was 300 ms. It's met until "ready", and only just for the whole request on a quiet PC, so the setting stays off. What it means: the first request after a pause takes about a third of a second longer, on a slowed-down laptop a second. Next to the seconds Claude thinks, that's hard to notice. It's worth trying for a week before deciding.

## When it doesn't sleep

- Any open connection, other than the notch's own stream
- A job or import running, or an update being installed
- A sign-in or connector sign-in waiting for its answer
- An SSH tunnel set up
- A terminal session that's open, or any session at work. One that `src/live.js` only knows by its requests (VS Code, Codex) doesn't count while it's idle
- Requests waiting for the internet, or a line being checked

While one of these is the only reason, it looks again after another 10 minutes.

## What's remembered

In `memory.json`, written when the gateway stops and deleted when it's read. Also after an update or a normal restart, which used to lose it. It has no requests, answers, prompts, keys or error texts of services in it.

| Kept only in memory before | Now |
|---|---|
| The last 60 events and today's counts (`events.js`) | Remembered, without the services' own words |
| Lines resting for a moment (`busyUntil`), what a Gemini model refused, the last "all out" message (`gateway.js`) | Remembered |
| Model lists (`chatgpt-models.js`, `google-auth.js`) | Remembered |
| Renewals that failed, limits already looked at, the last look for an update (`due.js`) | Remembered |
| The live snapshot (`live.js`) | The notch keeps showing the last one. There's no session when the gateway sleeps |
| Which line sessions and the desktop app use (`keyInUse` in `server.js`) | Not needed: only decides whether to write a log line |
| The connection being lost, and who waits (`link.js`) | Not possible: it doesn't sleep then |
| Jobs, imports, sign-ins, tunnels, checks under way | Not possible: it doesn't sleep then |
| One-time links for the app window (`appLinks`) | Not needed: they last 30 seconds |
| The unlocked key, settings, names of hosts, the found Claude Code, Antigravity's version, usage last written | Read or worked out again |

## Waking for scheduled work

`due.js` knows everything the gateway does without being asked, and when the next of it is due:

- A sign-in is about to run out: ten minutes before. If that fails, again after 5 minutes, then 10, 20 and so on up to 6 hours, and not at all once the sign-in was refused, until somebody signs in.
- An account's limit ends: its numbers are read once.
- The look for a new version: once a day.

An awake gateway has one timer for the next of these. That replaced four repeating ones, whether the gateway may sleep or not. One that goes to sleep writes the moment to `wake.json`, and the notch program sets one timer for it. After that work it sleeps again after a minute.

Usage isn't refreshed while nothing runs. It's read when a request goes out, or when the panel or the app opens, if the numbers are older than 5 minutes.

A computer that was asleep fires missed timers when it wakes. The work waits for the network, up to 2 minutes, and is then done in one go. Without a network it's put off by 10 minutes, then 20, up to 2 hours.
