# claude-nonstop

Keeps Claude Code, Codex and the Claude desktop app working through usage limits. Node gateway and CLI in `src/`, web page in `src/ui/index.html`, native desktop parts in `native/` (Rust, new).

**Read `native/BRIEF.md` first: it is the current job, word for word, and its rules win over this file where they differ. Then read `native/PROGRESS.md` (what is done, what is next, what is untested) and `native/DECISIONS.md` (choices made along the way). Read them again after any context compaction.**

## Commands

- `npm test` runs every Node test (`node --test`). One file: `node --test test/ui.test.js`.
- `cargo test --workspace` and `cargo clippy --workspace -- -D warnings`, run inside `native/`.
- `cargo build --release` inside `native/` before measuring anything. Debug builds give meaningless numbers.

`test/connectors.test.js` has one test that needs the internet (it contacts mcp.linear.app).

## Specs

Read the one that covers your task before you plan. Don't load all of them.

- `native/spec/architecture.md`: the parts, who starts whom, what may run in the background
- `native/spec/live-state.md`: states, Claude Code hooks, endpoints, JSON
- `native/spec/notch.md`: the notch, exact sizes and behaviour, how to build it on Windows
- `native/spec/widget.md`: the taskbar widget
- `native/spec/app-window.md`: the app's new look and its window
- `native/spec/budget.md`: the CPU and memory limits, and how to measure them
- `native/spec/sleeping-gateway.md`: stopping the gateway while nobody uses it (step 8)
- `native/spec/connection.md`: what happens without a connection, and every message
- `native/spec/install.md`: installing, updating, removing and signing the native programs
- `native/spec/macos-linux.md`: the other two systems, and what a person must check there
- `native/design/README.md`: which picture and source file shows what

## Rules

1. **Nothing in the background may poll.** No repeating timer, no file checked on an interval, no `sleep` loop. Block until an event arrives. A one-shot timer set for a known moment is fine.
2. **The resource budget is a test, not a goal.** If a change breaks `native/spec/budget.md`, fix the change. Never raise a limit without asking me.
3. **No Node dependencies.** `package.json` stays without any. Rust crates are allowed in `native/`, but each one needs a reason, and none may start an async runtime or its own threads in the notch.
4. **No webview in the notch or widget.** A webview belongs only in the app window, and its process ends when the window closes.
5. **Status colours appear only in the notch, its panel and the widget.** The app window is black, white and orange.
6. **The design wins on looks.** Match the pictures in `native/design/screens`. If something can't be built as drawn, show me the closest version and say what differs.
7. **Never lose a feature.** The current page does more than the new pictures show. Everything it does today must still work.
8. **Secrets.** Never log, print or store hook contents, prompts, tokens or keys. Never pass a token on a command line.
9. **Windows, macOS and Linux all stay working.** Code for one system goes behind a platform module, and CI must pass on all three.
10. Tests use fakes and an isolated home folder (`test/helpers.js`). Never run a test against my real `~/.claude-nonstop` or `~/.claude`.

## Writing

Commit messages, README text and UI copy are plain sentences that say what changed for the person using it. One change per commit. Don't push, tag or release unless I ask.
