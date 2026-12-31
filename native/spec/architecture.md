# Architecture

## The parts

| Part | Made with | Runs |
|---|---|---|
| Gateway (`src/`) | Node, no dependencies | From login on. With "Sleep when nobody uses it" switched on, only while something uses it |
| Notch and widget (`native/notch`) | Rust, no webview | While one of them is on, asleep until an event |
| App window (`native/app`) | Rust with the system's web view, shows the gateway's page | Only while the window is open |

The gateway stays in Node. It is about 11,600 lines that work and are tested, and it can sleep instead of being rewritten.

The gateway starts at login and starts the notch. `install.md` says how the native programs get onto a computer.

## Folders

```
native/
  Cargo.toml        workspace
  core/             no OS calls: data model, state colours, shape, drawing to a bitmap
  notch/            the always-on program (binary: claude-nonstop-notch)
    src/win/  src/mac/  src/linux/
  app/              the window (binary: claude-nonstop-app). A web view is a dependency here only
  gate/             talking to the gateway, and starting it. Both programs use it
  glass/            the blurred desktop behind a window, on Windows
  measure/          what a program costs, for the budget test
```

`core` draws icons, rings, the notch shape and the panel into bitmaps, so they look the same on every system. Each platform folder does only four things: make the window, hand bitmaps to the system compositor, take input, and learn what is under the notch.

## How they talk

```
Claude Code  --HTTP hook-->  gateway  --live stream-->  notch and widget
any tool     --requests--->  gateway                    |  clicks (switch, refresh)
app window   <--page and API--  gateway  <---------------+
```

- Everything is on 127.0.0.1. The notch keeps one connection open and blocks on it.
- State is worked out in the gateway, in one place, and covered by the Node tests. The notch only draws what it is told.
- Hooks go to the gateway's own address. A session can't work without that address anyway, so hooks add no new way to fail.

## What the gateway does in the background today

These are in the code as of version 1.27.0 (commit `a64a8bf`) and must go or change:

| Where | What it does | Change |
|---|---|---|
| `src/server.js:258` | Checks `state.json` every 1.5 s | `fs.watch` on its folder |
| `src/server.js:250` | Checks `config.json` every 3 s | Same |
| `src/server.js:252` | Checks the hosts file every 5 s | `fs.watch` on its folder |
| `src/supervise.js:347` | Every open session reads its event file 4 times a second | `fs.watch` on that file |
| `src/supervise.js:300` | Every open session on API keys asks every 5 min whether an account is free again | Ask while a turn runs. It could only move when a turn ends anyway |
| `src/ui.js:728` | Pings each live stream every 25 s | Skip the ping when the client asks for `?ping=0`, as the notch does |
| `src/desktopadvice.js:106` | Looks every 60 s or less | Look when a request, check or usage result arrives |
| `src/usage.js:143`, `src/server.js:281` | Every 5 min | Step 8 replaces them with one wake-up at the next moment that matters |

`fs.watch` can report a change twice or miss one on network drives. Read the file again on every report, ignore reports with no real change, and keep one safety re-read when a client connects. `src/watch.js` does this for all of them. It watches the folder, not the file, because the files are replaced by a rename.

A small POST from each process that writes `state.json` was planned as well. It isn't needed: the watch reports within a few milliseconds, and a POST would need a token, so every short command would have to unlock the vault first.

## Access

Add a `notchToken` beside the existing tokens in the vault. The gateway writes it, with the port, to `notch.json` in the claude-nonstop home folder, readable only by the user (mode 0600, and the user profile's own permissions on Windows).

That token may only read the live state, pick a line, start a check, change notch settings, ask for a one-time app link, and tell the gateway three things only the notch can see (`/api/answered`, `/api/network`, `/api/look`). It must not read keys, tokens or settings, and must not work on any other route. The `uiToken` never leaves the gateway except through the one-time link flow in `app-window.md`.

Keep the checks that exist: loopback only, known host names only, `sameToken` for comparing.
