# Product

<!-- impeccable:product-schema 1 -->

## Platform

Windows, macOS and Linux: a command line tool, a local gateway, and a page that also has a window of its own. On Windows a notch at the edge of the screen and a taskbar widget.

## Stack

Zero-dependency Node.js CLI. The page is one HTML file (inline CSS and JS) and its font, served by the tool's own local server on 127.0.0.1 under a strict CSP: nothing from any other server. The native parts in `native/` are Rust. They're optional: without them everything else works the same.

## Users

Developers who use Claude Code: the maintainer and the teammates they share the tool with. They open the app once to add subscription accounts and API keys, then now and then to check what's in use, add a top-up key, fix a sign-in, or bring chats together. The rest of the time the notch or the widget says all there is to say.

## Product Purpose

claude-nonstop keeps a coding agent working through plan limits. Each Claude Code session starts on the first subscription account with usage left, then falls back to the person's own API keys, one by one, as each runs out. Success: setup in about two minutes, then never thinking about session or weekly limits again.

## Positioning

A relay with a fixed order: account 1 → account 2 → … → API key 1 → key 2 → …. API keys switch mid-request through a local gateway, so a running session never notices a key running out. Subscription sign-in always goes through Anthropic's own flow; the tool never holds subscription credentials.

## Operating Context

- CLI: `claude-nonstop` (or plain `claude` after setup) picks the account or key at launch.
- Local gateway on 127.0.0.1 serves the CLI and the Claude desktop app (via its Configure Third-Party Inference setting).
- The app opens from the Start menu, the notch, or `claude-nonstop ui`; without it, the same page opens in the browser through a one-time link.
- The notch and the widget show what Claude is doing and what's left, and use next to no power.

## Capabilities and Constraints

- Accounts: add (opens Anthropic sign-in in the browser), sign in again, check usage, turn on/off, reorder, remove. The main account is the normal Claude Code login and can only be turned off.
- API keys: add (hidden input), test, rename, reorder, remove. States: works, used up (skipped for a cooldown), kept (problem not caused by the key), not checked.
- Secrets encrypted at rest; the encryption key lives in the OS credential store. Full keys are never shown again after saving.
- Chats: every one on this computer and in each account's cloud, brought here or merged into one.
- Apps: Claude Code, Codex, the Claude desktop app, Cursor and others, and connectors for the desktop app.
- Settings: the notch and the widget, theme, starting at login, the plain claude command, cooldowns, updates, models and effort.
- Without a connection, requests wait and go out when it's back. Nothing is marked, and no conversation moves.

## Evidence on Hand

No screenshots, logos, testimonials or usage numbers exist. Do not invent any.

## Product Principles

1. The relay order is the product: always show what runs now and what runs next.
2. Problems surface first; healthy things stay quiet.
3. Secrets are handled visibly carefully: masked, never echoed, never sent anywhere but to the service they belong to.
4. Setup should take minutes and need no reading.
5. Messages say what happened, whether it fixes itself, and what to do if it doesn't.
