# Decisions

Made without asking, as `native/BRIEF.md` says. Newest last.

1. **The handoff folder moved to the top of the repository.** `PROMPTS.md` says its contents belong beside `src`. They were one level too deep, in `claude-nonstop-handoff/`.
2. **Fixed the tests before starting.** Eight failed on this PC before any change, so "tests pass" would have meant nothing. Two of the causes were real bugs, not test problems (see `PROGRESS.md`).
3. **`CLAUDE.md` says the rules in the brief win over its own.** It says "ask me" in several places, and the brief says not to.

## Part 1

4. **503 after the wait, as the brief says, though 408 would read a little better.** Both are sent again by Claude Code and both show our text. At the very end Claude Code adds "This is a server-side issue, usually temporary" after a 503, and nothing after a 408. The brief asks for a 503 by name, and it's also what Codex sends again. To change it: the first `return` with `connection` in `reply()` in `src/causes.js`.
5. **424 for "fix something first".** Signed out, a key not accepted, everything paused. With 401 or 403, Claude Code adds "Failed to authenticate" and VS Code offers its own sign-in, which isn't the one that's missing.
6. **No Stop hook for VS Code.** Tested with the extension's own program (2.1.358): Claude Code already continues a reply that was cut off. A Stop hook made it continue twice and showed "stop hook problem".
7. **Token counting isn't held.** Claude Code estimates the count by itself when it can't get it, so waiting would only slow it down.
8. **Another service may take over only while the first one really can't be reached.** The brief wants other lines tried, and no conversation moved by being offline. So the first service is checked again right before a request goes to another one.
9. **A key that isn't accepted has its own verdict, `refused`.** It rests like one without credit, but is never called "out of credit".
10. **A server error (5xx) keeps the service's own status.** Claude Code picks its waiting time by it, and it isn't the account's fault, so no other line is tried. This is as before; only the words are new.
11. **The supervisor listens to more failures.** Claude Code reports a key without credit as `unknown`, which the old hook didn't match, so a session on API keys never moved on. Every failure is still confirmed before anything moves.
12. **The reply of a finished turn is no longer written to the supervisor's event file.** It was there for a moment on every turn and nothing used it.

## Step 1

13. **`fs.watch` alone, without a POST from each process that writes `state.json`.** See `architecture.md`.
14. **Other tools are `thinking` during a request and `working` between a tool call and the next request.** The spec had `working` for any request. This way the states mean the same as with hooks. For it, a reply that passes through is searched for the few fixed words that mark a tool call, and nothing else.
15. **A request is cancelled when its client leaves before the answer starts.** It used to run on, which spent usage on an answer nobody got. It's also how a stopped turn is seen before Claude Code 2.1.335.
16. **A session on API keys looks for a free account while a turn runs,** not every 5 minutes around the clock.

## Step 2

17. **DirectComposition without a graphics device, instead of Windows.UI.Composition.** The first throwaway test: `Windows.UI.Composition` needs a Direct3D device for its surfaces, which alone can take more than the 10 MB the notch may use. Here each picture is a small hidden (cloaked) layered window, whose content DirectComposition shows and moves. The animations run in the window manager just the same. Measured: a turning bitmap costs our process 0.00 ms of CPU, 0 wake-ups and 0.9 MB in 20 s.
18. **Movement goes in 8 steps a second, not on every frame.** The window manager's own work was measured by comparing 53 random rounds with and without a turning icon, on this PC (i5-10210U, Intel graphics):

    | Movement | Extra work of the window manager |
    |---|---|
    | every frame (60/s) | 26.0 ± 1.4 ms/s, 2.6% of a core |
    | 30 steps/s | 16.5 ± 1.5 |
    | 20 steps/s | 9.6 ± 1.1 |
    | 12 steps/s | 6.4 ± 1.4 |
    | the limit | 5.0, 0.5% of a core |

    It costs about half a millisecond for each changed frame, so only fewer frames help. At 8 steps the dots turn like a classic spinner, 12 steps a round. All parts step at the same moments, so the four bars cost no more than one icon. To change it: `STEPS_A_SECOND` in `core/src/motion.rs`.
19. **Two windows: one shows, one feels.** The pictures' window lets everything through and has room for the light around the notch. A second, invisible one is exactly as large as the notch and gets the pointer. So the transparent corners and the light never catch a click.
20. **Pressing on the thin line.** The second throwaway test, with real mouse input over a window that records what it gets. The spec's way (make the window click-through, then send the press on) doesn't work: the change takes effect too late, and Windows ignores a second press of a button that's already down. What works: hide the feeling window, send a release and then the press. Click, press and hold, drag, right click and double click all reach the window beneath.
21. **No connection has its own look:** the three dots, grey and still, grey rings, and a thin line in three equal parts. The design has five states; this sixth one follows its rule that every state differs in shape, not only in colour.
22. **Our own rasteriser** (exact coverage, about 300 lines) instead of a graphics crate. The only library in `core` reads the font.
23. **Rust with the `gnullvm` target on this PC.** Microsoft's build tools need an administrator, and PATH may not be changed. Everything is in `%LOCALAPPDATA%\claude-nonstop-build` and can be deleted. CI builds with Microsoft's tools.

## Step 3

24. **The shortcut is Windows + Alt + C.** The spec asks for one and names none. If another program has it, the notch goes on without it.
25. **The right-click menu is Windows' own.** The design doesn't draw one. A native menu brings its own keyboard, screen reader and light or dark look, at no cost while it's closed.
26. **With more than two sessions, the panel shows one session and "2 more in the app".** The design has room for two rows, and the note needs one of them. A session that needs an answer always comes first, so it's never the one that's left out.
27. **Screen reader support starts with the first question.** Windows' accessibility parts take about 1 MB, so they're loaded when a screen reader asks and not before.
28. **The notes under the ring are worked out, not guessed.** "Will last at this pace" compares what's used with how much of the window has passed. When it won't last, it says until when: "Lasts until about 4:10 PM". With less than a tenth of the window gone there is no pace yet, so nothing is said.
29. **While the panel is open, one timer runs each minute** so that "Resets in 1 h 13 min" stays right. It's a one-shot timer, set again only while the panel is open. Closed, there is none.

## Step 4

30. **Where there's room is asked of the accessibility tree.** On Windows 11 the taskbar's own windows report wrong places: here the buttons ended at 1137 and its window said 1049. The accessibility tree has every button's real place. It's asked on a short-lived thread, and only after Explorer has reported a change, so it costs nothing in between. If it doesn't answer, the middle is worked out from the Start button.
31. **"Left" is the first gap from the left that's wide enough.** With centred buttons that's the far left, or beside Windows' weather button. With left-aligned buttons it's right after them. "Right" is only beside the notification area: anywhere else it would jump about as apps open.
32. **On a light taskbar the widget has a dark plate.** White rings and numbers can't be seen on it otherwise. The plate and its colour are the design's own (`TaskbarWidget.dc.html`, `ground`).
33. **The blur behind the glass panel is Windows' own** (`DWMWA_USE_HOSTBACKDROPBRUSH`, Windows 11), made when the panel opens. The design also raises the colours' saturation to 150%, which this didn't do at first (it does now: 52). Without transparency effects, in battery saver and on Windows 10 the panel is solid dark.
34. **A panel that opened by itself closes after 10 seconds,** or as soon as Claude has its answer, unless the pointer is on it.
35. **A panel opened with a click** closes when the pointer leaves it, with a second click on the widget, or when another window comes to the front. After the click there's 0.9 s to get from the widget to the panel.
36. **With one ring, its number is what runs out first,** the session or the week, because that's what the ring shows.
37. **The tests bring a taskbar of their own** (`--bar`). Changing the alignment, size or theme of the real one, or restarting Explorer, would have disturbed whoever is using this PC.

## Step 5

38. **The points joined by lines behind the page are gone.** The design has none, they were only decoration, and they were drawn 30 times a second for as long as the page was open. Everything else the page could do is still there (`spec/page-features.md`).
39. **In a browser the page has a dark ground with three soft glows,** because there's no desktop to show through. In the app window the desktop shows through.
40. **The window's own buttons show only in the window.** In a browser that corner stays empty, and says "Reconnecting…" when the gateway can't be reached. The design has no place for that word.
41. **The globe rests.** The design's globe sways all the time. The spec says to stop when nothing moves, and that rule won.
42. **"All accounts" in Settings has a white ring where the design has a red one.** The page may only be black, white and orange. The real widget keeps its red.
43. **A pick counts at once.** The page and the notch used to show the line the last request went to, so a plug that was just moved sprang back until the next request. Now picking a line, or going back to automatic, makes the gateway forget where the last request went.
44. **Cloud chats are listed when Sessions is opened, never by themselves.** Asking costs a request for each account. One account that can't answer says so and doesn't hold up the others.
45. **Merging cloud chats brings them here first.** Merging needs their files. Codex tasks come as files and not as a chat, so they can be brought but not merged, and the page says so.
46. **"Start at login" and the claude command can be switched in the page,** as drawn. Only the next login changes: the gateway that's answering isn't stopped or started.
47. **"Choose several at once" stays beside the design's list of connectors.** Every change of connectors asks for permission once on Windows, so adding five one by one would ask five times.
48. **The chosen chat a merge continues is the first one picked,** as drawn. It used to be a new chat, which is still a choice.
49. **Fonts are served without signing in.** They're public files, and the browser fetches them before anything else.

## Step 6

50. **The window is made with wry and tao, not with Tauri.** They're the two crates Tauri itself is made of: a window, and the system's own web view in it. The rest of Tauri is for apps that bring their own pages, talk to Rust through commands and update themselves, and this window does none of that. Without it the program is 0.8 MB, has no permission system to get wrong, and nothing in the page can reach further than four window buttons.
51. **The page can say seven words to the window:** minimise, maximise, drag, pull the top edge, try again, close. Anything else is ignored. It's told only which kind of window it's in. The window goes nowhere but to the gateway's own address. Links that lead out open in the browser, and only if they're `https`.
52. **The desktop shows through a blur of our own, not Acrylic.** Acrylic brings its own tint and grain, loses its blur when the window isn't in front, and is the one Tauri's documentation calls slow. The blur here is what Windows gives the notch's panel as well (`native/glass`). Dragged with a real mouse, the window stays at most 8 pixels behind the pointer, so nothing has to change while it moves. This replaces decision 33: colours are now 1.5 times as strong as in the desktop, as designed, and bright parts are held back so that text stays readable over a white window.
53. **The window's corners are the ones Windows gives every window,** about 8 pixels instead of 20. With its own corners it would lose the system's shadow, snapping and resizing.
54. **In the window, "In use" is a lighter orange,** and in light mode the window is a little less clear. Otherwise the text wouldn't reach 4.5 to 1 over every wallpaper.
55. **The scroll bar lies over the page,** so the window's buttons stay in the corner.
56. **A second start only brings the window forward.** It knocks at the first one through an event (Windows) or a socket (macOS, Linux) that only the same person can use.
57. **`native/gate` and `native/glass` are crates of their own,** because the notch and the window both need them.

## Step 7

58. **Both programs always have the same path,** `~/.claude-nonstop/native/`, instead of a folder for each version. A pin on the taskbar, a Start menu entry or a firewall rule would break with every update otherwise. The spec had left this open.
59. **The gateway starts the notch.** One thing starts at login, not two that wait for each other. Switching "Start at login" off covers both.
60. **The notch program ends when the notch and the widget are both off.** Nothing to show, so nothing runs.
61. **A new gateway fetches its programs itself, 12 seconds after it starts,** instead of the old one fetching them before the update. That also works for the update from version 1.27, which knows nothing of them, and for a first download that failed.
62. **Each new program is started once with `--version` before it's used.** A program that can't start here, because a system library is missing, never replaces one that works.
63. **CI builds the programs, the publisher signs them.** The release key stays where it was. `scripts/release.js` takes only what CI built from exactly the commit that's released.
64. **Uninstalling now also deletes the Node.js the installer brought,** and `--purge` deletes the small files that used to stay behind.
65. **Copies installed with npm get the programs too.** Their signature is checked the same way.

## Step 8

66. **The gateway has no repeating timers any more, whether it may sleep or not.** One timer is set for the next thing that's due (`src/due.js`). Usage is read while requests go out or a page is open, and not otherwise. New versions are looked for once a day instead of every hour, so an urgent fix takes up to a day to arrive. "Check now" is in the settings.
67. **The notch program holds the addresses on macOS and Linux as well,** instead of `launchd` and `systemd`. Node.js can't take a socket from `launchd`, and one way is easier to trust than three.
68. **The gateway asks before it sleeps.** Only the notch program knows whether somebody is just connecting, so it decides, under the lock that lets connections in.
69. **What's remembered survives every restart now,** not only sleeping: today's counts used to be lost with each update.
70. **It stays off.** A whole request that wakes it takes 263 to 301 ms on this PC when it's quiet, up to 370 ms when it isn't, and 640 to 1,050 ms on battery. The limit was 300 ms.
71. **With the setting on, the notch program goes on running when the notch and the widget are both off,** because it holds the addresses.

## Steps 9 and 10

72. **macOS and Linux share the notch's logic, Windows keeps its own.** The Windows version was finished and tested when they were written. Moving it onto the shared code would have risked it for nothing anybody sees.
73. **The Linux notch has no library of the system in it.** X11, Wayland and D-Bus are spoken directly, and it's built with musl. One file runs on every Linux. The crates for X11 and Wayland are written in Rust, start no threads and no async runtime. D-Bus is 300 lines of our own, because its usual crates bring one or the other.
74. **GNOME on Wayland gets X11 windows and the tray icon, no extension** (`spec/macos-linux.md` compares both).
75. **Over an app, the thin line lets everything through on macOS and Linux.** Feeling the pointer without being able to pass clicks on would block the app's own tabs and buttons.
76. **Where a Linux desktop doesn't say what's under the notch, it stays a thin line.** Being too small is less in the way than being too large. "Stay" in the settings changes that.
77. **The limit for the moving icon stays at 30 ms on Linux,** though it measures 52 in a virtual machine here. An empty program that only wakes up as often already costs 34 there.
78. **What the panel says is cut off at its shape while it grows,** on every system. Before, it stuck out for a few hundredths of a second.
79. **Failing requests share the question whether the internet works at all** for half a second. On Linux ten waiting requests used to ask it ten times.
