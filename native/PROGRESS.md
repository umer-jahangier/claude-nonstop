# Progress

Kept up to date while the work in `native/BRIEF.md` is under way. Read this and the brief after any context compaction.

## Rules that are easy to forget

- Never touch the gateway on port 43117, the real `~/.claude-nonstop` or the real `~/.claude`. This session runs through them.
- Every test uses a temporary home and another port (`test/helpers.js`, `isolate()`).
- The person's PC may be running other work. At most 4 test files at once.
- Working files have CRLF line endings here (git `autocrlf`); the repository has LF.

## Before the work: state of the tests

At `a64a8bf`, 8 tests failed on this PC, and the suite took 132 s. All fixed, and it takes about 33 s now:

- `findClaude()` took another copy's `claude` shortcut for Claude Code, which then started itself again and again until something stopped it. Fixed in `src/claude.js`, with a test.
- The live stream sent nothing, not even its headers, until its first ping 25 s later. Fixed in `src/ui.js`.
- The rest were tests that assumed macOS or Linux, or a fixed time.

## Done

- Base: specs in place, tests green on Windows.
- **Part 1**: connection problems and honest messages. Behaviour in `native/spec/connection.md`. 36 new tests (`test/connection.test.js`, `test/reconnect.test.js`). Also run with the real Claude Code 2.1.332 and the VS Code extension's program 2.1.358 against a service that breaks: away for 5 s, 3 min and 6 min, and cut off partway, in `-p` mode, in a real terminal and in the extension's mode.

- **Step 1**: live state (`src/live.js`), hooks, tokens, stream, settings, one-time app links. No file is checked on a timer any more (`src/watch.js`); a test starts the real gateway and counts. Tried with the real Claude Code 2.1.332 in a terminal: thinking, idle, and Esc.

- **Step 2**: the closed notch on Windows (`native/core`, `native/notch`, `native/measure`). All states, four edges, thin line, numbers, dragging, shrinking and hiding, dropping down for 5 s, full screen, lock, battery saver, reduced motion, reconnecting. `--demo` shows it without a gateway. Compared with the design at 100% on the screen and at 125% and 150% in drawn pictures.

- **Step 3**: the open panel (`core/src/panel.rs`, `notch/src/win/open.rs`), with real data and working buttons, the right-click menu, Windows + Alt + C, Tab and Escape, screen reader support, and the notch's settings on the Settings page. Compared with the design on all four edges, and in these cases: no accounts, one account, eight lines, an API key active, signed out, long and non-Latin names, no sessions, four sessions, checking, one service down, no gateway.

- **Step 4**: the taskbar widget (`core/src/widget.rs`, `notch/src/win/{bar,glass}.rs`): three looks, numbers, left or right side, the glass panel above it, opening by itself, the tray icon as a choice and where there's no room, its right-click menu and its settings. Checked with pictures: centred and left-aligned, 100, 150 and 200%, hiding itself, light theme, many apps, over a white window; and on this PC's real taskbar, left and right, with the real tray icon.

- **Step 5**: the new look (`src/ui/index.html`, `DESIGN.md`, `PRODUCT.md`). Everything the page could do is listed in `spec/page-features.md` and was tried in a real browser, 50 checks, with made-up data. New: Sessions, the timer, usage that comes back, switches for starting at login and the claude command, checking for updates. Compared with the seven pictures; light mode, dialogs, narrow windows and reduced motion looked at.

- **Step 6**: the app's own window (`native/app`, wry and tao). Visible after 0.14 s. Dragged, resized, maximised, restored and closed with a real mouse; at most 8 pixels behind the pointer. Pictures over a bright and a dark wallpaper and over a white window. A second start brings the first one forward. Nothing is left 5 seconds after closing (`native/app/tests/window.rs`). Used and old links are refused (`test/live.test.js`).

- **Step 7**: installing, updating and removing (`src/native.js`, `spec/install.md`). Tried with the real programs in a folder of its own: signed download, start with the gateway, replacing a running notch, both switched off and on, removal without a trace (`test/native-real.test.js`). Refused: not signed, signed for another version or another kind of computer, changed afterwards. `test/uninstall.test.js` removes a whole installation.

- **Step 8**: the sleeping gateway, off by default (`spec/sleeping-gateway.md`). `test/sleeping.test.js` runs it with the real notch, a key locked by Windows and a stand-in for Anthropic: sleeping, waking, ten at once, what's remembered, an open page, the notch program gone, switched off and on. The real Claude Code 2.1.332 woke it three times without an error. The gateway's repeating timers are gone in any case (`src/due.js`).

- **Step 9**: macOS, written and compiled without a warning. The notch has run on a Mac only in CI, where nobody sees it. `spec/macos-linux.md` says what a person must check.

- **Step 10**: Linux, run in this PC's Ubuntu (WSL) with a real X server: `native/notch/tests/linux.rs`, the tray icon against a stand-in for the desktop's bar, all Node tests, and the sleeping gateway with the Linux notch.

- `node scripts/try-local.js on` and `off`: this version with the person's own accounts, and back. Tested in a folder of its own (`test/try-local.test.js`).

### Building the native parts here

    source /tmp/rust.sh      (or set these by hand)
    CARGO_HOME, RUSTUP_HOME and CARGO_TARGET_DIR: %LOCALAPPDATA%\claude-nonstop-build\{cargo,rustup,target}
    PATH for this shell only: ...\cargo\bin and ...\mingw\bin
    RUSTUP_TOOLCHAIN=stable-x86_64-pc-windows-gnullvm
    CARGO_BUILD_JOBS=1       (with more, this PC runs out of memory while other work is going on)
    WebView2Loader.dll       has to lie beside the app here. Builds with Microsoft's tools, as in CI, have it inside

### Measured on this PC (i5-10210U, Windows 11, 1920×1080 at 100%)

| Notch, 60 s | CPU | Wake-ups | Private memory | Limit |
|---|---|---|---|---|
| Nothing happening | 1.2 ms | 0 | 1.5 MB | 5 ms, 5, 10 MB |
| Icon moving | 1.1 ms | 0 | 1.4 MB | 30 ms, 10 MB |
| Hidden | 0.4 ms | 0 | 1.4 MB | 5 ms, 5, 10 MB |
| Thin line | 1.3 ms | 0 | 1.5 MB | 5 ms, 5, 10 MB |
| No gateway | 0.4 ms | 0 | 1.3 MB | 5 ms, 5, 10 MB |
| Notch and widget | 0.9 ms | 0 | 2.1 MB | 5 ms, 5, 10 MB |
| Both, moving | 0.6 ms | 0 | 2.1 MB | 30 ms, 10 MB |
| Panel open | | | 1.9 MB | 40 MB |
| Glass panel open | | | 3.3 MB | 40 MB |
| Closed again ten times | | | 1.9 MB, 3.2 MB with the glass | 10 MB |

Other numbers from this PC:

| | Measured | Limit |
|---|---|---|
| Gateway, nothing happening, a minute | 0.4 ms, 2 wake-ups | 10 ms, 10 |
| One hook, as Claude Code waits for it | 1.9 ms, at most 4.2 | 5 ms |
| App window closed | Nothing left after 5 s | the same |
| A request that wakes the sleeping gateway | 263 to 301 ms on a quiet PC, up to 370 otherwise; 640 to 1,050 on battery | 300 ms, so it's off |
| The same on Linux (WSL) | 156 to 196 ms | 300 ms |
| Linux, icon moving, a minute | **52 ms** (an empty program that wakes as often: 34) | 30 ms |

## Next

- Nothing is left from the brief. What a person has to do: the checks in `spec/macos-linux.md`, and what's listed below.
- CI has passed on Windows, macOS and Linux, on the fork the pull request comes from (commit `dce0052`, 17 jobs).

## Untested

- Codex, Cursor and the Claude desktop app aren't on this PC. Their waits come from Codex's source and Anthropic's documentation, not from running them.
- Real sleep and real Wi-Fi changes. The parts that notice them are tested with a jumped clock and closed sockets.
- macOS: nobody has seen it. In CI the notch started, kept running and stayed within the limits, which are doubled there. How it looks, clicking it, the menu bar item and the app window are untested. Linux: not on a real desktop (KDE, Sway, GNOME), nor its Wayland part, which WSL has no layer for, nor the app window with WebKitGTK.
- The window manager's share at 8 steps a second is worked out from the measured line (about 4 ms/s), not measured by itself: other programs on this PC keep it busy.
- An administrator's window under the thin line: the code is there, but starting one needs a prompt only a person can answer.
- Two screens, and a real 150% screen.
- The widget after a real restart of Explorer, a real light or left-aligned taskbar, and one that really hides itself: tested with a taskbar of our own that does the same.
- Windows 10.
- The page against real cloud chats, a real desktop app and a real Codex. They aren't on this PC; the tests use stand-ins.
- `install.ps1` and `install.sh` with the notch and the app window: no published release has them yet. CI has installed and removed claude-nonstop without them on all three systems.
- The programs for ARM64, macOS and Linux on somebody's own computer. CI builds them, and its tests pass there.
- `scripts/release.js` with real archives from CI.
- A PC with Smart App Control on, and what an antivirus says to the programs.
- A PC without Microsoft's web view (some Windows 10). The window then opens the page in the browser.
- The sleeping gateway over days, with the desktop app and with Codex. `PROMPTS.md` asks for a week of trying it.
- A crash of the notch program while the gateway sleeps, which Windows should answer by starting it again.
- The page with a screen reader. Names, roles and live regions are there; nobody has listened to it.
