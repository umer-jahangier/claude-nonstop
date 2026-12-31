# The notch

Pictures: `native/design/screens/notch-*.jpg`. Exact source: `native/design/source/NotchClosed.dc.html`, `StateIcon.dc.html`, `Ring.dc.html`, `Panel.dc.html`, and `NotchDesktop.dc.html` for movement. All sizes are at 100% scaling.

## Closed

- 72 × 28, pure black (`#000000`), attached to the edge. Outer corners flare into the edge with radius 6, inner corners are radius 12. `notchPath(length, thickness, 6, 12)` in `native/design/code/notch-shape.js` gives the path, `notchTurn` turns it for each edge. On the left and right it is 28 × 72 and stacks its contents.
- Contents: state icon 15 × 15, gap 10, double ring 20 × 20, centred. **No text.**
- A soft glow in the state colour outside the shape: 7 px blur.
- "Show numbers" adds the session percentage and makes it 106 long (94 × 34 on a side edge). Archivo, 12 px, weight 680, width 88%. At a limit it shows the time usage returns, like `3:50`.

### Colours

| State | Icon glow | Icon | Outer ring | Inner ring |
|---|---|---|---|---|
| thinking | `#FF7A1A` | `#FF9440` | `#FF7A1A` | `#FFC394` |
| working | `#22D873` | `#4BEB93` | `#2BDD7B` | `#B4F7D2` |
| needs | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#B9B2AB` |
| limit | `#FF3B2E` | `#FF5A4E` | none | none |
| idle | `#3E93FF` | `#6BADFF` | `#4C9BFF` | `#BBD9FF` |

### Rings

Drawn in a 48-unit box. Outer: radius 20.5, the session left. Inner: week left. Both start at the top and go clockwise with round ends.

| Size | Outer width | Inner radius | Inner width |
|---|---|---|---|
| Under 40 px | 6.6 | 11.9 | 5.4 |
| 40 px and up | 6 | 13.4 | 4 |

A single ring, as in the accounts row, has no inner ring and is 5.4 wide, or 7 when smaller than 24 px.

- Unfilled track: white at 17%. At a limit there is no fill, and the track is red: 40% for a double ring, 66% for a single one.
- Subtract half the line width from the length so round ends don't overshoot. At 99.5% and above, draw a full circle.
- A signed-out line is a dashed grey ring (5 on, 5 off). A ready line is `#F2ECE6` with a faint glow.
- Glow: the same arc blurred twice, at `size × 0.05 + 0.6` and `size × 0.16 + 1`.

### Icons

`native/design/icons/*.svg`, 24-unit box. Glow is the icon blurred at 12% and 34% of its size, under the sharp one.

| State | Icon | Movement |
|---|---|---|
| thinking | Three dots | Turns once every 1.5 s |
| working | Four bars | Each stretches between 42% and full height, at 0.62, 0.78, 0.54 and 0.70 s, back and forth |
| needs | Exclamation mark | Fades between 45% and 100%, 0.85 s, back and forth |
| limit | Stop sign | Still |
| idle | Moon | Still |

Everything is still when the system asks for reduced motion, in battery saver, when the notch is hidden, and while the screen is locked or off.

## Thin line

56 long and 4 thick (5 for needs), on `#0B0908`, inner corners 3, with a gradient that is bright in the middle. Its window is 56 × 8, to leave room for the glow and the pointer.

| State | Pattern along the line |
|---|---|
| working, idle | One bar as long as the session left |
| thinking | Dashes, 10.5% each, every 14.3%, for as much as is left |
| needs | A long and a short piece, like an exclamation mark: 8 to 64%, 70 to 86% |
| limit | Two halves with a gap: 0 to 38%, 62 to 100% |

The pattern differs for every state, so it reads without colour.

## Staying out of the way

| Situation | Notch |
|---|---|
| Nothing under it | Full size |
| A window under it, "Shrink" | Thin line. Clicks go to the window beneath |
| A window under it, "Hide" | Slides off the edge |
| A window under it, "Stay" | Full size |
| Something is full screen | Always hidden |
| State becomes needs or limit | Drops to full size for 5 s, then goes back. Not over full screen |

- It never takes keyboard focus and never appears in Alt+Tab or the taskbar.
- It opens after the pointer rests on it for 320 ms (within 5 px), so passing over does nothing. It closes 260 ms after the pointer leaves (6 px margin).
- Drag it to move it. It follows the pointer after 6 px, snaps to the nearest edge on release and keeps its place along that edge.
- Right-click: Icon and ring, Thin line, Show numbers, the four edges, Hide for an hour.

## Open panel

372 × 440, the same black shape with inner radius 24, growing out of the closed notch. Four rows, as drawn:

1. **Now.** 100 px double ring with a 30 px state icon inside. Line name, state word ("At limit" for limit), session and week left with reset times. Under it, "Resets in 1 h 13 min" and a short note: "Will last at this pace", "Nothing used yet", or "Continues by itself" at a limit. An API key shows "Credit, pay as you go" and "Never resets".
2. **Sessions.** Icon, name, detail, Show. The Show button is orange when that session needs an answer. Two at most, needs first, then newest. With more, the second row says "3 more in the app".
3. **Accounts.** Up to five 38 px rings with an icon, short name and percentage or return time. Clicking one uses it. "Next: Studio" on the right. With more than five, show the active, the next, then in order.
4. **Actions.** Switch for me (on means no pin), when it was last checked with a refresh button, Open app.

Show brings that session's window forward: walk up from the session's process until one owns a visible window. In Windows Terminal this finds the window, not the tab. If nothing is found, hide the button.

Movement is a spring: 0.42 s and damping 0.74 to open, 0.36 s and 0.70 to close, 0.36 s and 1.0 for the thin line. The closed contents fade out in the first fifth, and the panel fades in from 35% to 80%, scaling from 0.9.

It must work with a screen reader and the keyboard: Windows + Alt + C opens it, Tab moves, Escape closes. The panel can take focus only when opened by keyboard.

## Building it on Windows

Use the `windows` crate. Check current Microsoft documentation as you go.

- **Window.** `WS_POPUP` with `WS_EX_NOREDIRECTIONBITMAP`, `WS_EX_TOPMOST`, `WS_EX_TOOLWINDOW` and `WS_EX_NOACTIVATE`. Answer `WM_MOUSEACTIVATE` with `MA_NOACTIVATE`. Per-monitor DPI awareness in the manifest.
- **Drawing.** `core` draws each layer to a bitmap once. DirectComposition shows and moves them, without a graphics device (`DECISIONS.md` 17), 8 steps a second (18). They run in the system compositor, so our thread stays asleep. Redraw a bitmap only when its content or the scaling changes.
- **Loop.** One thread in `GetMessage`, one blocked reading the gateway's stream that posts a message to the first. Plain `TcpStream` and a small parser, no HTTP crate and no async runtime.
- **What is under it.** `SetWinEventHook`, out of context, for foreground change, move and size end, minimise start and end. `EVENT_OBJECT_LOCATIONCHANGE` fires constantly across the system, so listen to it only for the foreground window's own process and thread, and move that listener when the foreground changes. Read the window's real bounds with `DwmGetWindowAttribute` and `DWMWA_EXTENDED_FRAME_BOUNDS`.
- **Full screen.** Compare those bounds with the monitor, not the work area. Ignore the desktop and shell windows.
- **Asleep and locked.** `WTSRegisterSessionNotification`, and `RegisterPowerSettingNotification` for the display state and battery saver.
- **Changes.** Handle `WM_DPICHANGED`, `WM_DISPLAYCHANGE`, and the `TaskbarCreated` message after Explorer restarts.
- **One copy only.** A named mutex. A second start does nothing.

### The hard part: click-through and hover together

A window that lets clicks through gets no pointer events, so it can't tell when the pointer rests on it. A global mouse hook would wake us on every movement anywhere, which breaks the budget.

Build this first as a small test, and tell me what you found:

1. Keep the thin line able to receive the pointer. It covers only 56 × 8.
2. On the first pointer move, start the 320 ms one-shot timer.
3. If a button goes down before it opens, hide the window that feels the pointer at once, send a release and then that press on with `SendInput`, and show it again when the pointer has left. (Making it see-through instead takes effect too late: `DECISIONS.md` 20.)
4. Windows blocks step 3 for apps running as administrator. When one is in front, make the line fully click-through, with no opening on hover.

Test it over a maximised browser (tabs sit right there), a terminal, and an administrator window. If it feels wrong anywhere, use the fallback: fully click-through over apps, opening by keyboard shortcut or widget.

## macOS and Linux, later steps

`macos-linux.md` says how it was built, and what a person still has to check.

- **macOS.** A borderless, non-activating `NSPanel` at status-bar level, Core Animation for movement. On a MacBook with a camera notch, sit beside it or wrap around it, using `NSScreen` safe areas. Check what permission reading other windows' positions needs, and prefer a way that needs none.
- **Linux.** `wlr-layer-shell` where the desktop offers it (KDE, Sway, COSMIC and others). X11 through `x11rb`. GNOME on Wayland has no layer-shell, so it needs a small GNOME Shell extension, or the top bar widget only.
