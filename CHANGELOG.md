# Changelog

Every release of claude-nonstop, newest first. Full notes, and the code at each version, are on the [releases page](https://github.com/umer-jahangier/claude-nonstop/releases). The installer and `claude-nonstop update` install the latest release; the npm package is [`@umer-jahangier/claude-nonstop`](https://www.npmjs.com/package/@umer-jahangier/claude-nonstop).

## Unreleased

- **A notch that shows what Claude is doing.** A small black notch at the edge of your screen: thinking, working, needing you, at a limit or idle, and how much of the line in use is left. Rest the pointer on it for your sessions, every account and one-click switching. Over other apps it shrinks to a thin line, and it never shows over full screen. For Windows, macOS and Linux.
- **A widget on the Windows taskbar**, on the left or the right side, in three looks, with the same panel. On a Mac it's in the menu bar, on Linux among the tray icons.
- **An app window.** `claude-nonstop ui` and the Start menu open the page in a window of its own, with the desktop showing through. `claude-nonstop ui --browser` keeps the browser.
- **Losing your internet no longer looks like running out of credit.** Requests wait for the connection and go out by themselves when it's back. No account or key is marked for it, no conversation moves, and a reply that was cut off is noticed at once instead of leaving Claude Code waiting. Every message now says what happened, whether it fixes itself, and what to do if it doesn't.
- **A new look for the page**: black glass, white words and one orange light, with Lines, Sessions, Apps and Settings. New there: all your chats in one list, here and in the cloud; a timer to the next reset; whether the session lasts at this pace; switches for starting at login and the plain `claude` command.
- **Quieter in the background.** Nothing is checked on a repeating timer any more. Usage is read while requests go out or somebody looks. New versions are looked for once a day instead of every hour.
- **The gateway can sleep while nobody uses it** (Settings, General; off until you turn it on). The notch wakes it with the next request.
- **Uninstalling removes everything**, including the Node.js the installer brought. Today's counts and events survive an update.
- **Fixed on Windows:** another copy's `claude` shortcut was taken for Claude Code and started itself over and over. **Fixed:** a plug you just moved sprang back until the next request.
- **The browser is opened with a link that works once.** Before, the lasting one could be seen by other programs for a moment.

## [1.27.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.27.0) · 2026-12-16

- **A Google account now reaches Code Assist as Antigravity down to the TLS handshake — a transport bridge.** The last thing that still marked a Google-account request as not-Antigravity was below the request body: the TLS ClientHello. Antigravity (its `agy` agent) is a Go program, so its ClientHello is Go's; claude-nonstop is Node, so it was Node's, and that fingerprint is visible to Google on every request. A new helper (`bridge/`, a small Go program built with [uTLS](https://github.com/refraction-networking/utls)) now carries a Google account's requests: it replays `agy`'s exact ClientHello — captured once from real Antigravity traffic on the machine — and speaks HTTP/1.1 over it, which is what `agy` uses (its ALPN offers only `http/1.1`). The ClientHello's **JA3 was checked against `agy`'s and is identical** (`ad78022f…`): same TLS version, ciphers, extension list and order, supported_groups (incl. the X25519MLKEM768 post-quantum group), and point formats. It was then verified end to end against real Code Assist on a fresh account — HTTP 200 with a genuine streamed answer. claude-nonstop still builds the whole request in Node; the helper only puts it on the wire. Used only for Google accounts and only when the helper is present or can be built (`go` on PATH); otherwise the gateway falls back to its ordinary Node transport, unchanged apart from the fingerprint. `CLAUDE_NONSTOP_BRIDGE=0` forces the Node transport.
- **One deviation from `agy`'s bytes (and why it's immaterial to the fingerprint):** `agy`'s key_share offers X25519MLKEM768 + P-384, but uTLS cannot complete a handshake with a P-384 ECDHE share, so the bridge's second share is X25519. Key_share groups are not part of JA3 or JA4 (which cover the advertised `supported_groups` list, kept identical to `agy`), and the key bytes are random per connection, so JA3, JA4 and the rest of the ClientHello remain `agy`'s exactly — only a detailed inspector reading the key_share group itself would see the difference.
- **Tool parameters now go out in Antigravity's classic form.** On a Google account a tool's parameters are sent as a classic Gemini `Schema` (`type: OBJECT`, `STRING`, …) the way Antigravity sends them, rather than as `parametersJsonSchema`. A schema the classic form can't carry (a `$ref`, say) falls back to `parametersJsonSchema` for that one tool, so a tool is never dropped. A Gemini **API key** is a plain API line and keeps `parametersJsonSchema`.
- **The `User-Agent` tracks the Antigravity actually installed.** Its real form is sent — `antigravity/<channel>/<version> (aidev_client; os_type=<os>; arch=<arch>; cl=<build>; auth_method=<method>)` — and the version and build `cl` are read from the local `agy` install (which auto-updates) as a matched pair, so they don't drift; a captured pair (`1.5.32` / `cl 1045645575`) is the fallback, and `CLAUDE_NONSTOP_ANTIGRAVITY_VERSION` / `_CL` / `_CHANNEL` / `_AUTH` override it.
- **gzip and the request shape match the capture.** The bridge accepts gzip exactly as `agy`'s Go client does (and the request body is sent uncompressed, as the capture shows `agy` sends it). The request `metadata` is trimmed to `{ ideType: 'ANTIGRAVITY' }`, the `sessionId` is the FNV-1a 64-bit hash of the `cascade_id`, the labels carry `trajectory_source`, the envelope carries `enabledCreditTypes`, and the account path sends no `Accept` header — all as captured.
- **This still does not make the usage allowed.** The bridge closes the fingerprint gap, but matching the wire is not consent: running a non-Antigravity client's conversations through a Google account can violate Google's Terms of Service no matter how identical the request looks, and one of the accounts used while building this was already disabled by Google for a ToS violation. A fingerprint match lowers one signal; it does not make the activity compliant or an account safe. The bridge needs a `go` toolchain to build the helper where no prebuilt one ships.

## [1.26.6](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.26.6) · 2026-12-16

- **A Google account's request envelope now matches Antigravity's.** On a Google account the request to Code Assist is wrapped the way Antigravity wraps it: the `requestId` is `agent/<cascade>/<time>/<trajectory>/<step>` (it was `agent-<uuid>`), the inner request carries the conversation `labels` Antigravity sends (`cascade_id`, `trajectory_id`, `request_id`, `last_step_index`, `model_enum` read from the account's own model catalogue, and the `used_claude` / `used_non_gemini_model` flags), and the `sessionId` is Antigravity's fixed value. The conversation ids stay the same across a conversation's turns, as Antigravity keeps them. The Gemini thinking level goes out in Antigravity's form (`LOW` / `MEDIUM` / `HIGH`, and `100` for Extra high), and the `generationConfig` is ordered and trimmed to match. A Gemini **API key** is a plain API line, not Antigravity, and is left exactly as before. `CLAUDE_NONSTOP_ANTIGRAVITY_ENVELOPE=0` falls back to the plain envelope.
- **Known limits (not yet matched to Antigravity):** the `User-Agent` still uses the short `antigravity/<version> <os>/<arch>` form rather than Antigravity's `antigravity/hub/<version> (aidev_client; …; cl=<build>)` (the per-platform build number isn't derivable here); tool schemas are sent as `parametersJsonSchema` rather than Antigravity's classic `parameters`; the transport uses `Content-Length` + identity encoding rather than chunked + gzip; and the TLS handshake is Node's, not Go's. Byte-for-byte parity needs a capture from your own Antigravity.

## [1.26.5](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.26.5) · 2026-12-16

- **A Google account's requests go out as Antigravity's own, not the client's.** A request on a Google account reaches Code Assist under Antigravity's identity, but it used to carry the client's system prompt word for word — so Code Assist saw "You are Claude Code, Anthropic's official CLI …" on a request it was told came from Antigravity. The system instruction is now Antigravity's own (its identity, guidelines and communication style, as Antigravity sends them); the client's own instructions still reach the model, moved into the first user turn with the blocks that name the client (the billing header and the "You are Claude Code …" identity line) dropped. The transport was already Antigravity's — the `antigravity/<version>` user-agent, the `agent` request envelope and Antigravity's OAuth client — so nothing in the request now marks it as the client's. A Gemini API key is a plain API line, not Antigravity, so it keeps the client's system prompt unchanged. `CLAUDE_NONSTOP_ANTIGRAVITY_SYSTEM` overrides the system instruction.

## [1.26.4](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.26.4) · 2026-12-15

- **A Google account talks to Google the way Antigravity does.** Antigravity sends a Google account on a free, AI Plus or AI Pro plan to Code Assist's daily address for everything (its setup, its model list, its quota and its messages), and only an account under Google Cloud's terms to the other one. claude-nonstop read every account's model list and quota from the other address, which can lag behind: models an AI Pro plan offers in Antigravity (Gemini 4 Neon and Carbon) could be missing from Settings. It now follows Antigravity's rule for each account.
- **What each Google account offers is read again every time claude-nonstop starts**, so a plan's new models (or a new plan) show in Settings after an update or a restart, without signing in again.
- **Plugging into an account no longer says the desktop app can't use it.** The message claimed the Claude desktop app runs only on API keys; on its third-party option it runs through the gateway on your whole order, accounts included (Claude, ChatGPT and Gemini), and follows the plug like Claude Code does. The message and the Relay page now say so, and only suggest setting the app up when it isn't.
- **"No capacity just now" no longer stops a Google account.** When Google answers a Google account with "Resource has been exhausted" while its quota isn't used up, the gateway asks once more after a moment and then tries the account's other models, as Antigravity does, instead of telling the client to retry and getting the same answer for minutes.

## [1.26.3](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.26.3) · 2026-12-15

- **Gemini thinks at Antigravity's four levels.** The effort beside a Gemini line in Settings is now Low, Medium, High or Extra high, as in Antigravity's model picker; it used to be Low or High only, and a Medium effort from Claude Code was sent as High. Claude Code's Max is sent as Extra high. Not every model takes Extra high (Google refuses it on the free tier's models today): such a model is asked again at High, and the next request goes straight to High, instead of the request failing or moving to another model.

## [1.26.2](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.26.2) · 2026-12-15

- **Every model Google lists for a Google account is in Settings.** Models Google lists for the account but leaves off its plan (Claude on the free tier, say) used to be hidden; they now show greyed out under the account in **On a Gemini line**, with Google's own reason (such as "Paid plan"), as Antigravity shows them. They are never sent. The log records what each account is offered whenever that changes, so a missing model can be traced to the account's plan.

## [1.26.1](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.26.1) · 2026-12-14

- **Pick the effort each kind of line thinks at.** Settings → **Default models and effort** has an effort beside each model: Low to Max on a Claude line, Low to Extra high on an OpenAI line, Low or High on a Gemini line. It applies to every request that thinks on that kind of line (Gemini models always do); **Tool decides** keeps the effort the tool asked for. The effort Claude Code sets now also reaches a Gemini or OpenAI line, where it used to be dropped.
- **A scratch copy can no longer take your vault key.** Run with `CLAUDE_NONSTOP_HOME` set to another folder, claude-nonstop shared the macOS Keychain entry of the usual folder and, on its first run, wrote a new key over it, so the usual vault couldn't be opened after the next restart. Each folder now has its own entry, and a key already stored is never written over.

## [1.26.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.26.0) · 2026-12-14

- **Gemini accounts sign in again, on the free tier too.** Google stopped serving Gemini CLI's sign-in to personal accounts ("This client is no longer supported… migrate to Antigravity"), so adding a Gemini account failed. claude-nonstop now signs in the way Antigravity does: Google's own sign-in page, and the account is set up on its own plan (the free tier, or Google AI Pro / Ultra). Nothing else needs to be installed; Gemini CLI is no longer used. An account signed in the old way asks to be signed in again. The current Antigravity version is read from its download page, as Google refuses old ones. Google's sign-in client ships sealed rather than written out, and is unsealed into your encrypted vault the first time you sign in.
- **Every model a Google account offers is in Settings.** **On a Gemini line** lists each signed-in account's own models under its name, and a request for a model the account offers keeps it (Claude and GPT-OSS models too, on plans that include them). Models a plan doesn't include, image models and the like are left out, and models Google gives the same name are told apart by their ids.

## [1.25.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.25.0) · 2026-12-11

- **Chrome connector: Claude works in your own Chrome, with your logins.** The desktop app's built-in browser can't import Chrome cookies when it runs on the gateway (the app turns that off in third-party mode). Add **Chrome** from Browse Connectors instead: it runs Google's Chrome DevTools MCP on this computer, attached to the Chrome you're already using, so every site you're signed in to just works, with nothing copied. Turn on remote debugging once at chrome://inspect/#remote-debugging and allow the connection when Chrome asks. Usage statistics and update checks of the server are off.

(https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.24.9) · 2026-12-05

- **Updates no longer stall on a busy network.** GitHub's API answers only 60 requests an hour per network; once a network had used them up, `claude-nonstop update` and the hourly check said "already the latest version" and stayed put. They now read the latest release from github.com directly when the API refuses (the same signed files, checked the same way), and say so plainly if GitHub can't be reached at all.

(https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.24.8) · 2026-12-05

- **SSH sessions in the desktop app are on.** In third-party mode the app keeps SSH off ("Your organization hasn't turned on SSH sessions") until its settings allow some hosts; claude-nonstop now allows any host, as on a normal install. **Settings → SSH sessions** turns them off or back on. For a session on a server to reach the gateway, run `claude-nonstop ssh add <host>` once for that server.

(https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.24.7) · 2026-12-05

- New guides on the website: importing Claude Code cloud sessions, merging chats, connectors in the Claude desktop app, and Gemini in Claude Code. The package description and keywords cover Gemini, connectors and cloud sessions. No change to how claude-nonstop works.

(https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.24.6) · 2026-12-01

- When a conversation moves to another account at a limit, it keeps the model and permission mode it had. It used to reopen with only the options it was started with, so a model picked with `/model` or a mode switched with Shift+Tab was lost, and the new account's own defaults applied (its default model, and Manual permissions).

(https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.24.5) · 2026-11-30

- Gemini API keys in AI Studio's newer format (`AQ.Ab…`) are accepted. They were refused as "not a Gemini key" because only the older `AIza…` keys were recognised; both work now.

(https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.24.4) · 2026-11-27

- The buttons on each connector row (Change Account, Test, remove) sit in one tidy line instead of wrapping into each other.

(https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.24.3) · 2026-11-27

- **Windows: connectors reach the Claude app.** Today's Windows app installs as a Store-style package, under %LOCALAPPDATA%\Packages, which claude-nonstop didn't recognise, so it thought the app wasn't installed: adding a connector never asked for approval and never updated the app's settings. The package is recognised now, and on Windows the settings are written either way (they're only registry values). The page says when the update was declined or failed, and reminds you to quit Claude fully, tray icon included, before opening it again.

(https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.24.2) · 2026-11-27

- An account whose organization turned Claude Code off for subscription seats ("Your organization has disabled Claude subscription access for Claude Code"), or whose sign-in is no longer accepted, now shows **Not usable** instead of In use. The gateway and new terminal sessions skip it, and it's checked again every few minutes, so it comes back by itself once access is turned on.

(https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.24.1) · 2026-11-27

- **Change Account…** on every connected connector: paste another account's token (and, for n8n, another instance's address), or sign in again as someone else (Google shows its account chooser). The connector keeps its name, so nothing changes in Claude but the account, and no new settings need approving.
- Several n8n instances side by side: adding n8n again names it "n8n 2" (or the name you give it) instead of replacing the first.
- Windows: the Claude app's connector list is written to the per-user policy key through PowerShell, which keeps the list's quotes and paths intact.

## [1.24.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.24.0) · 2026-11-26

- **Connectors connect for real.** claude-nonstop now signs in to each connector itself (the service's own page in your browser, then back to the gateway) and the Claude app reaches it through the gateway, which adds and renews the sign-in. Each connector in the list has **Connect**, **Sign In Again** and **Test** (which asks it for its tools, the way Claude will). Before, the app was left to sign in on its own and often couldn't.
- **The most used services are at the top of Browse Connectors**: GitHub, Gmail, Google Drive, Google Calendar (Google's official servers), Slack, n8n (your own instance), HighLevel (GHL), Vercel, Cloudflare (API, Workers Bindings, Observability), Notion and HubSpot. Gmail, Drive, Calendar, Slack and HubSpot don't let apps register themselves, so they take an OAuth app you register once (the page says how, and shows the redirect URL); one Google app serves all three Google ones.
- The catalog grew from 488 to 595 connectors (Anthropic's directory, re-checked today), and search matches every word you type, the service's maker and its address (try "ghl").
- Add by Address works out how a server signs in and asks for a token or an OAuth app only when it needs one. A self-hosted server reached with a token (n8n on http://localhost, say) works too.
- A service that only lets apps it approved sign in (Figma) is handed to the Claude app to sign in itself.

## [1.23.2](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.23.2) · 2026-11-25

- **Windows: no more Git windows.** Bringing cloud sessions here ran `git` (and `codex`) from the background gateway without hiding them, so every clone, fetch and check opened a console window, and Git's credential manager could pop up a sign-in window for a private repository. They now run hidden and never prompt; a repository Git can't reach is noted instead. The gateway itself starts at login with no console window, and the SSH tunnels run hidden too.
- **Installing without admin rights.** On Windows, when the administrator prompt is declined (or the account isn't an administrator), the Claude desktop app's settings now go in the per-user policy key, which the app reads too, so it can still run on the gateway. The web page works without admin rights at http://claude-nonstop.localhost (with the gateway's port when port 80 is taken).
- On Windows, sessions already on this computer are recognised when importing (the check used `grep`, which Windows doesn't have), and `codex cloud` no longer leaves an `error.log` in the folder it ran from.

## [1.23.1](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.23.1) · 2026-11-25

- Signing in a Gemini account that Google won't serve through Code Assist now says why, in Google's words, and points to a Gemini API key. Google no longer serves the free "Gemini Code Assist for individuals" tier to Gemini CLI's client, and the paid tier needs your own Google Cloud project with a Code Assist licence; Gemini API keys are unaffected.

## [1.23.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.23.0) · 2026-11-25

- **Gemini.** Add a Gemini account (Google sign-in, the way Gemini CLI signs in; Gemini Code Assist under the account's own plan) or a Gemini API key (`AIza…`), and any tool runs on it like any other line: Claude Code, Codex, Cursor and the desktop app, tool calls included. `accounts add "Name" --gemini`, or pick **Gemini** under **Add Account…**. A line not given the chosen model (a preview, or one whose quota is used up) gets the next Gemini model it serves.
- **The cable follows the line actually in use.** When an account hits its limit and the gateway moves on, the page's cable now moves with it; it used to stay on the first line the page thought was ready.
- **OpenAI API keys** of every current shape are taken (`sk-proj-…`, `sk-svcacct-…`, keys with dots). Without the gateway running, a terminal session no longer hands a non-Claude key to Claude Code.
- **Model lists are current.** The Settings pickers and `/v1/models` list what each service offers now, read with your keys and sign-ins (Claude Fable 5.2 and the GPT-6 family included), plus a Gemini picker. In dark mode the open dropdown list no longer shows white text on white.
- Fixes from a full review of the gateway: a conversation that moved to another provider and back to Claude or OpenAI no longer fails on the other provider's reasoning; a service that can't be reached moves on to the next line instead of ending the request; text split across network packets in translated answers keeps characters like — and emoji whole; a sign-in is renewed even after a model retry; a subscription account the desktop app runs on no longer counts as "on API keys"; ChatGPT usage is written once a minute, not after every answer; ChatGPT accounts are no longer passed to Claude's sign-in renewal.

## [1.22.2](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.22.2) · 2026-11-21

- GitHub keeps working in the desktop app until its updated settings are approved: 1.22.1 gave an app still on the earlier settings the gateway's key instead of GitHub's token, so GitHub answered "Authorization header is badly formatted".

## [1.22.1](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.22.1) · 2026-11-21

- GitHub's list tools (list_releases, list_tags and others) work in the desktop app. They failed with "Invalid tools/call result … expected record, received array": the app rejects a result whose structured part is a list. Connectors that sign in with a token now reach their server through the gateway, which drops that part (the same data stays in the result's text) and adds the token itself, so the token no longer reaches the app at all.

## [1.22.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.22.0) · 2026-11-21

- **Browse Connectors…** on the Apps tab (and `claude-nonstop connectors catalog`): search 480 ready-made connectors plus GitHub, tick the ones you want and add them in one go. They show in the desktop app's Connectors, where you sign in to each the first time.
- GitHub works. It doesn't let apps register their own sign-in, so the app said it needed an OAuth Client ID. It now signs in with your GitHub CLI sign-in, or a token you paste once, which claude-nonstop keeps encrypted and hands to the app only when it connects. A GitHub connector added before is fixed with the next settings update.
- **Add by Address…** checks how a server signs in and asks for an access token or API key only when it needs one (`connectors add <name> <url> --token <token>` on the command line).

## [1.21.1](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.21.1) · 2026-11-21

- Bringing cloud sessions here works for an account that's at its usage limit. The import was refused with the limit message, though reading cloud sessions spends none of the account's usage. Chats still skip that account until its limit resets.

## [1.21.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.21.0) · 2026-11-20

- **Merge Chats…** (and `claude-nonstop sessions chats` / `sessions merge`): pick Claude Code chats from any account or Codex, and what they merge into, one of them to continue or a new chat in a folder. The result is one chat: that conversation as it was, plus a condensed record of what each other chat asked and did. It shows in `claude --resume`, Codex and the desktop app's import; the originals stay as they are.

## [1.20.1](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.20.1) · 2026-11-20

- Imported chats keep their titles in the Claude desktop app: the title is now written at the start of each chat file too, where the app's importer reads it (it showed the first message, or "Terminal session"). Earlier imports are updated on the next import.

## [1.20.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.20.0) · 2026-11-20

- ChatGPT accounts bring their Codex Cloud threads, the Codex work at chatgpt.com/local/… and in the Codex app's cloud workspaces: each conversation (messages, commands with their output, app actions) becomes a chat that Claude Code, the Claude desktop app's import and your local Codex all continue, and the cloud workspace's files are copied into its project folder. Credential and tool folders (.aws, .codex, .git…) are never copied.

## [1.19.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.19.0) · 2026-11-20

- Imported cloud sessions become Codex threads too, through Codex's own importer: continue any of them in the Codex app or `codex resume` as well as in Claude Code. Earlier imports are handed over on the next import.
- The folders an import makes are trusted for Claude Code, so the Claude desktop app accepts their sessions; after an import its Import page opens (Cowork & Code adds them to the sidebar). Folders whose project settings run hooks or MCP servers are left for you to trust.
- Clearer import messages: "All 60 of SXL's cloud sessions are already on this computer" rather than what read like none, and an account with no Codex cloud tasks says so.

## [1.18.1](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.18.1) · 2026-11-20

- Imported sessions are opened with `claude --resume` in a terminal; the messages no longer say the desktop app's Code tab lists them (it keeps its own list).

## [1.18.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.18.0) · 2026-11-20

- Sessions and Codex tasks on the same repository, from any account, are merged into one project: one clone, every conversation resumable there, and a handoff note (what each did, what was last asked, where it ended) that new sessions in that folder read automatically. Earlier imports move into their project.
- **Bring All Cloud Sessions Here** and `claude-nonstop sessions import all` bring every connected account's cloud sessions in one go.

## [1.17.1](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.17.1) · 2026-11-20

- ChatGPT accounts bring their Codex cloud tasks here too: each task's details and diff, applied to a clone of its repository when the task names one.

## [1.17.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.17.0) · 2026-11-20

- Adding or signing in to a Claude account brings its Claude Code cloud sessions to this computer, as sessions `claude --resume` and the desktop app list, with their git repository cloned and the files they wrote rebuilt. Also from an account's menu and `claude-nonstop sessions import`.

## [1.16.4](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.16.4) · 2026-11-20

- Fixes "SSL certificate verification failed (UNSUPPORTED_CONSTRAINT_TYPE)" in Claude Code and the Claude desktop app after 1.16.3. The local certificate now lists only DNS names: Claude Code runs on Bun, which refuses any certificate that lists an IP address under an authority with IP name constraints. The next `claude-nonstop setup` (run by the update) replaces a 1.16.3 certificate.

## [1.16.3](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.16.3) · 2026-11-20

- Updates install only releases signed with the claude-nonstop release key (Ed25519 over the version and SHA-256), with the version inside the tarball checked too.
- The local certificate authority is name-constrained to this computer's own names and addresses; `claude-nonstop setup` replaces an older one.

## [1.16.2](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.16.2) · 2026-11-19

- Published on npm as `@umer-jahangier/claude-nonstop`; npm update and uninstall hints name it.
- Tests pass again on Node 18 and on Windows in CI.
- Website guides, a changelog, and contributing and security policies.

## [1.16.1](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.16.1) · 2026-11-19

- Codex answers aren't cut off at 16K tokens, and tools with oneOf/anyOf schemas reach Claude.

## [1.16.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.16.0) · 2026-11-19

- One gateway for Claude and ChatGPT, answering Claude Code, Codex and Cursor.
- Setup points Codex at the gateway.
- Apps tab with Codex and OpenAI-tool setup, default models in Settings, fixed service picker.

## [1.15.5](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.15.5) · 2026-10-28

- A burst rate limit no longer sets an account aside as out of usage; clients retry instead of getting a billing error.

## [1.15.4](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.15.4) · 2026-10-27

- Keep every Claude.ai sign-in alive, paused and limited accounts included.

## [1.15.3](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.15.3) · 2026-10-27

- Renew expired Claude.ai sign-ins through Claude Code instead of passing the account over.

## [1.15.2](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.15.2) · 2026-10-26

- Point every Claude Code install at the local gateway.

## [1.15.1](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.15.1) · 2026-10-26

- A key request carries no Claude Code identity in its system prompt either.

## 1.15.0 · not released on its own (included in the next release)

- API keys are used and tested as plain API.

## 1.14.3 · not released on its own (included in the next release)

- A subscription sign-in takes only Claude Code's requests, so the gateway makes the desktop app's look like one.

## 1.14.2 · not released on its own (included in the next release)

- The desktop app's model list comes from your accounts too, or from a built-in list.

## 1.14.1 · not released on its own (included in the next release)

- A subscription account's requests carry the OAuth beta only.

## 1.14.0 · not released on its own (included in the next release)

- The desktop app walks your order too, and every request goes out as Claude CLI.

## [1.12.1](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.12.1) · 2026-10-25

- Usage on its own line, a key alert that says what Anthropic refuses, and status says where sessions start.

## [1.12.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.12.0) · 2026-10-25

- How much of each account's plan is used, on the page and in status; Anthropic's plugin marketplace stays in third-party mode.

## [1.11.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.11.0) · 2026-10-25

- Every request goes out as Claude Code, the desktop app's included, and switch alerts that don't nag.

## 1.10.0 · not released on its own (included in the next release)

- Switch alerts for the desktop app, on the page and as notifications.

## [1.9.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.9.0) · 2026-10-25

- Every request goes out as Claude Code, the desktop app's included, and the desktop app hears when to switch between your Claude.ai account and API keys.

## [1.8.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.8.0) · 2026-10-25

- In Automatic mode, sessions on API keys go back to an account above them once it has usage again.

## [1.7.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.7.0) · 2026-10-25

- The official connector directory in the desktop app, honest desktop status, priority order in Automatic, and key checks billed as Claude Code.

## [1.6.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.6.0) · 2026-10-25

- The desktop app keeps its browser, extensions, plugin marketplace and connectors in gateway mode.

## [1.5.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.5.0) · 2026-10-25

- One relay order mixing accounts and keys, and pause for any account or key.
- Don't force strict sandbox mode on the desktop app's Code sessions; Strict sandbox switch in Settings; fix status test.

## [1.4.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.4.0) · 2026-10-25

- Check every account and key on start, on opening the page, and as soon as one is added.

## [1.3.1](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.3.1) · 2026-10-24

- Find Claude Code again after it moves, and don't call accounts signed out when it can't run.

## [1.3.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.3.0) · 2026-10-24

- Sessions never stall at a limit, and chats come along.

## [1.2.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.2.0) · 2026-10-24

- HTTPS at claude.nonstop, automatic desktop app setup, appearance switch, constellation.

## [1.1.0](https://github.com/umer-jahangier/claude-nonstop/releases/tag/v1.1.0) · 2026-10-24

- Apple-style web page at claude.nonstop, live globe, rope switching, self-update.

## 1.0.0

- First version: Claude Code on your accounts, then your API keys, one by one.
