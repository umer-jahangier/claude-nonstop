# Building it with Claude Code

Ten steps, one Claude Code session each. Every step leaves something that works, so you can stop after any of them.

## Once, before you start

1. Unzip this package into the top of your claude-nonstop repository, so `CLAUDE.md`, `.gitattributes` and `native` sit beside `src`. Commit them.
2. Install Rust and the C++ build tools (PowerShell):

   ```powershell
   winget install Rustlang.Rustup
   winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
   ```

   Open a new terminal, then check with `cargo --version`.
3. Run Claude Code on your Windows PC itself, not in WSL. Steps 2 to 7 need a real Windows desktop.

## For each step

1. Make a branch, for example `git switch -c step-1-live-state`.
2. Start `claude`, press Shift+Tab until it says plan mode, and paste the prompt. Steps 2 and 8 begin with a test, so start those in normal mode and switch to plan mode after it.
3. Read the plan and correct it. Then let it build.
4. Try it yourself with the "You check" list. Merge, then use `/clear` or a new session for the next step.

## Choices already made

Change any of these in the spec files before you start.

| Choice | Where |
|---|---|
| Red means every account and key is out, not just one | `live-state.md` |
| Writing a long reply shows as thinking, not working | `live-state.md` |
| The notch is on for new installs, and the widget is off | `live-state.md` |
| Over other apps, the notch shrinks to a line | `live-state.md` |
| At a limit or when Claude needs you, with both on, only the notch announces it | `widget.md` |
| Memory limit of 10 MB for the notch on Windows | `budget.md` |

---

## Step 1: live state and a quiet gateway

```text
Read native/spec/architecture.md, native/spec/live-state.md and native/spec/budget.md. Then read the current Claude Code hooks page at https://code.claude.com/docs/en/hooks and tell me if anything in live-state.md is out of date.

Build the live state in the gateway:
- src/live.js with the states, the /hook route, GET /api/notch, the ?only=notch&ping=0 stream, the notch and hook tokens, and the notch and widget settings.
- The HTTP hooks in src/supervise.js, and the traffic-based state for tools that don't use it.
- Every change in the "What the gateway does in the background today" table, except the rows for step 8.

Add tests for: each hook event and the state it gives, the order of states with several sessions, a permission prompt that is approved, a vanished session, left = 100 - used, each token refused on routes it may not use, and that no prompt, command or tool output reaches a log or a file.

Done when npm test passes, and a test shows that an idle gateway checks no file on a timer.
```

**You check:** use Claude Code as usual for an hour. Nothing should feel different, and there should be no "hook failed" messages.

## Step 2: the closed notch on Windows

```text
Read native/spec/notch.md, native/spec/budget.md and native/design/README.md. Look at the pictures notch-1-states, notch-2-on-desktop and notch-3-over-an-app.

First, before the plan, build two small throwaway tests and show me what you found:
1. A composition window that shows one bitmap turning, with our own process using no CPU.
2. The click-through and hover problem described in notch.md.

Then build native/core and native/notch for Windows: the closed notch and thin line, all five states with their movement, all four edges, dragging, shrinking over apps, dropping down for 5 seconds, full screen, lock, battery saver, reduced motion, and reconnecting when the gateway restarts. Leave the open panel for step 3.

Add --demo, which plays all states without a gateway. Build native/measure and the budget test.

Compare your result with the pictures side by side at 100% and 150% scaling, and show me screenshots of every state. Done when the budget test passes on this PC. Show me the numbers.
```

**You check:** drag the notch to each edge, maximise a browser under it and click the tabs beneath it, watch a full-screen video, lock and unlock.

## Step 3: the open notch and its settings

```text
Read native/spec/notch.md from "Open panel" on, and native/spec/live-state.md. Look at notch-4-open-over-an-app and notch-5-open-panel-all-states.

Build the open panel with real data and working actions: use an account, Switch for me, refresh, Show and Open app (it opens the browser page for now). Add the right-click menu, the opening movement, the keyboard shortcut and screen reader support. Put the notch settings in the current Settings page, in its current look.

Handle: no accounts yet, one account, more than five lines, an API key active, a signed-out account, long names, no sessions, more than two sessions, and the gateway not answering.

Done when every one of those has a screenshot, and memory returns to its closed limit within 15 seconds of closing the panel.
```

**You check:** for a day, notice each time you still open the full page. That is what the panel is missing.

## Step 4: the taskbar widget on Windows

```text
Read native/spec/widget.md and look at widget-1-taskbar and widget-2-each-system.

Add the taskbar widget to the notch program: the three looks, Show numbers, opening the panel, opening by itself when Claude needs me, either side of the taskbar, and the plain tray icon as another choice. Add its settings.

Go through the test list at the end of the Windows section and show me a screenshot of each. Done when the budget test still passes with the notch and widget both on.
```

**You check:** open many apps so the taskbar fills up, and turn auto-hide on and off.

## Step 5: the new look

```text
Read native/spec/app-window.md, "Step 5". Look at every app-* picture, and read native/design/README.md for where the code is.

Start by listing every feature, dialog, form, message and state in src/ui/index.html today. Show me the list before you change anything.

Then restyle the page as described, one screen at a time: Lines, Sessions, Apps, Settings, then every dialog. Show me a screenshot next to the design picture after each one.

Done when every item on your list works in the new look, npm test passes, the page makes no request to any outside address, and no green, red or blue is left.
```

**You check:** add an account, add a key, bring a cloud chat here, merge two chats, and drag the cable.

## Step 6: the app window

```text
Read native/spec/app-window.md, "Step 6", and the Access section of native/spec/architecture.md.

Build native/app with Tauri 2: one window, the page's own title bar, glass that shows the desktop, the one-time link, and a clean exit on close. Make claude-nonstop ui, Open app in the panel, and a Start menu entry open it.

Show me screenshots over a bright and a dark wallpaper, and over a white window. Test dragging and resizing for slowness.

Done when no process of the app is left 5 seconds after closing, a used link is refused, and a link older than 30 seconds is refused.
```

**You check:** open and close it ten times, then look in Task Manager.

## Step 7: installing and updating

```text
Read install.ps1, install.sh, src/service.js, src/update.js, scripts/release.js and .github/workflows/ci.yml.

Make the native programs part of installing, updating and removing claude-nonstop:
- CI builds them for Windows (x64 and ARM64) and runs the tests and the budget test.
- A release carries them, and they are checked with the same signature as the current download before they run. A download that fails the check is never used.
- install.ps1 installs the ready-made programs. Nobody needs Rust to use the app.
- The notch starts at login, if it is on. An update replaces a running notch and starts it again. Uninstalling removes everything.
- Without the native programs, everything still works as it does today.

Don't publish anything. Tell me what Windows SmartScreen will show for unsigned programs, and what a code signing certificate would involve.
```

**You check:** install, update and uninstall on a clean Windows user account.

## Step 8: the sleeping gateway

```text
Read native/spec/architecture.md, native/spec/budget.md and native/spec/sleeping-gateway.md.

Start by measuring how long the gateway takes to answer from a cold start on this PC, and what takes the time. Show me before you plan. If it can't get under 300 ms, tell me what that means for the first request after a pause, and whether you still recommend this step.

Then build it as described, behind a setting that is off at first.

Done when the gateway stops by itself after 10 quiet minutes, the next request works with no error in Claude Code, Codex and the desktop app, sign-ins stay valid over a weekend without use, and everything that was kept in memory survives.
```

**You check:** turn it on for yourself for a week before turning it on for everyone.

## Step 9: macOS

```text
Read native/spec/notch.md, native/spec/widget.md and native/spec/app-window.md for macOS.

Build the macOS parts of native/notch and native/app: the notch, the menu bar item and the window. Reuse native/core unchanged. If something in core has to change, explain why first. Handle MacBooks with a camera notch, several screens, Spaces and full-screen apps. Tell me about every permission macOS would ask for, and how to avoid it.

Done when the screenshots match the design and the budget test passes with macOS numbers. Propose those numbers from measurements.
```

This step needs a Mac.

## Step 10: Linux

```text
Read native/spec/notch.md and native/spec/widget.md for Linux.

Build layer-shell and X11 support in native/notch, a StatusNotifierItem, and the app window. For GNOME on Wayland, compare a small GNOME Shell extension with offering only the top bar icon, and recommend one before building it.

Test on KDE, Sway, GNOME on Wayland and one X11 desktop. Done when the screenshots match the design and the budget test passes with Linux numbers.
```

This step needs a Linux desktop, or virtual machines.
