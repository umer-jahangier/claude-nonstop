# macOS and Linux

Steps 9 and 10. Both share the notch's logic (`native/notch/src/desk`), which is tested without a screen on every system. What a system does its own way is behind the `Desk` trait: `src/mac` and `src/linux`. `native/core` draws everything, unchanged.

| | macOS | Linux |
|---|---|---|
| Window | Borderless `NSPanel` that never takes the focus, above the menu bar, on every space | `wlr-layer-shell` where the desktop has it (KDE, Sway, Hyprland, COSMIC and others), X11 elsewhere |
| What moves the icon | Core Animation, by itself | The notch shows the next finished picture eight times a second. On X11 the server keeps the pictures |
| Opening and closing | The outline grows with a spring in Core Animation | Drawn picture by picture for the 0.4 s it takes |
| What is under it | Where windows are, asked when another app comes to the front or the space changes | X11: the window manager's lists. Wayland: maximised and full screen, where the desktop says so |
| Full screen | Not on full screen spaces at all | Layer below full screen, or `_NET_WM_STATE_FULLSCREEN` |
| Shortcut | Control + Option + C | Super + Alt + C on X11. On Wayland, bind `claude-nonstop-notch --open` to a key in the desktop's settings |
| Widget | `NSStatusItem` in the menu bar, all three looks | A tray icon (StatusNotifierItem), one ring |
| Screen reader | VoiceOver reads and presses every button | Not yet. The app's page has the same things |
| Locked, asleep | The system's own notices | The screen saver's notice on the session bus |
| Less movement | "Reduce motion" and Low Power Mode | GNOME's and KDE's settings, read at the start |
| "Show" a session | Brings the app forward, not the window | X11 only. Wayland doesn't say which window belongs to which program, so there's no button |
| The app's window | The system's round buttons, vibrancy | Clear where the desktop puts windows together (Wayland), solid and dark on X11 |
| Starts | By the gateway | By the gateway, and with the desktop (`~/.config/autostart`), because systemd may start the gateway before there is a desktop |

## Differences from Windows

- **Over an app, the thin line lets every click and movement through.** Passing a click on needs a permission on macOS and isn't possible on Wayland. So it doesn't open by resting the pointer on it there; the shortcut, the menu bar or the tray icon opens the panel, and it still drops to full size when Claude needs you. This is the fallback `notch.md` names.
- **The panel that belongs to the widget is dark, not glass,** on both.
- **MacBooks with a camera:** where the notch would lie under the camera, it stands right beside it, on the nearer side.

## Permissions macOS asks for

None. Three things would need one, and are avoided:

| Would need | For | Instead |
|---|---|---|
| Accessibility | Passing clicks on, following other apps' windows as they move | Clicks go through; windows are looked at when another app comes to the front |
| Screen Recording | Other windows' names | Only their places are read, which is allowed |
| Input Monitoring | A shortcut through a key listener | Carbon's `RegisterEventHotKey` |

macOS may say once that "claude-nonstop" can run in the background, because the gateway starts at login. That was so before.

## GNOME on Wayland

It has no layer for things at the screen's edge. Two ways were compared:

| | A GNOME Shell extension | X11 windows and the tray icon |
|---|---|---|
| Notch | Everything works, it knows all windows | A thin line, because GNOME tells nobody where windows are. Full size when Claude needs you |
| Cost | A second program in JavaScript inside the shell. It has to be adapted for every GNOME version, twice a year, and reviewed by GNOME. A mistake in it can end the person's session | Nothing extra: the same code as for X11 |
| Install | From GNOME's site, then log out and in | Comes with claude-nonstop |

**Recommended and built: the X11 windows and the tray icon.** The tray icon needs GNOME's AppIndicator extension, which Ubuntu brings along. An extension of our own is worth it only if many people on GNOME ask.

## What was tested, and where

On this Windows PC, in its Ubuntu 26.04 (WSL, with a real X server):

- `cargo test`: the shared logic, D-Bus messages, the door for the sleeping gateway.
- `native/notch/tests/linux.rs`: where the notch stands on the screen, what it shows (pictures read back from the X server), where it feels the pointer, a click that opens the panel, a button in the panel, the gateway going away, a second copy, `--open` and `--quit`.
- The tray icon against a stand-in for the desktop's bar: registering late, every property, the picture, click and right-click.
- All Node tests, and the sleeping gateway with the Linux notch: a request that wakes it is answered after 156 to 196 ms.

| Linux, a minute | CPU | Wake-ups | Private memory | Limit |
|---|---|---|---|---|
| Nothing happening, hidden, thin line, no gateway, notch and widget | 0.0 ms | 0 | 1.3 MB | 5 ms, 5, 10 MB |
| Icon moving | **52 ms** | 480 | 2.1 MB | **30 ms**, 10 MB |

**The moving icon is over its limit there.** A program that only wakes up eight times a second and does nothing costs 34 ms a minute in this virtual Linux, and 49 ms when it also sends one small message; ours costs 52. On a real computer waking up is several times cheaper, so it's likely within the limit, but that has to be measured. The limit stays.

The macOS code compiles without a warning. **Nobody has seen it run.** In CI, `native/notch/tests/budget.rs` starts the notch on a Mac: it kept running and stayed within the limits, which are doubled there. That says nothing about how it looks or whether it can be clicked, and the app window has only been compiled.

## What a person must check

### On a Mac (one with a camera notch, one without)

1. `claude-nonstop-notch --demo`: all states in turn at the top of the screen, sharp, with moving icons. Compare with `native/design/screens/notch-*.jpg`.
2. `--demo needs --edge left --numbers`, then `right` and `bottom`: not over the Dock.
3. Rest the pointer on it: the panel grows out of it and closes after the pointer has left. Drag it to another edge. Right-click for the menu.
4. On a MacBook with a camera: the notch stands beside the camera, not under it.
5. Control + Option + C opens the panel. Tab, Shift + Tab, arrows, Return and Escape work, and the app that was in front has the keyboard again afterwards.
6. VoiceOver reads each part of the panel and can press the buttons.
7. Several spaces: it's on each. A full screen video: it's gone. A second screen: it stays on the one with the menu bar.
8. The left edge with a window over it: the thin line, and clicks reach the window.
9. The menu bar item in all three looks, light and dark menu bar; click and right-click.
10. Lock the screen and come back; close the lid for a minute; turn on Low Power Mode (the icon stands still).
11. The app: the desktop shows through, the three buttons are where the page leaves room for them, dragging, full screen, ⌘W and ⌘Q, the Dock icon, one window only.
12. No question for a permission appears at any time.
13. `cargo test --release -p claude-nonstop-notch --test budget -- --nocapture`. The limits are the Windows ones, with 25 MB of memory as a first guess for macOS. Propose others from what you measure, and don't just raise them.
14. The installer: `~/Applications/claude-nonstop.app` appears in Finder, Spotlight and Launchpad. It's a link to the real one; if Spotlight doesn't find it, it has to be copied there instead.
15. Gatekeeper: files the installer downloads have no quarantine mark and start without a question. Downloaded by hand in a browser they need "Open anyway", as long as they aren't signed with an Apple Developer ID ($99 a year) and notarised.

### On Linux

1. KDE Plasma (Wayland), Sway or Hyprland, GNOME on Wayland, and one X11 desktop such as Xfce: `claude-nonstop-notch --demo`, then points 2, 3 and 7 above.
2. Is the notch below full screen windows and above all others? Does it stay on top without a compositor (i3, Openbox)?
3. Hyprland and KDE place it at the very edge, and scaling of 125% and 200% is sharp.
4. The tray icon on KDE, and on GNOME with the AppIndicator extension; the panel opens near it.
5. Lock the screen: the icon stops moving (GNOME and KDE).
6. After logging in: the notch is there when systemd started the gateway before the desktop.
7. The app's window with WebKitGTK 4.1: moving, resizing, the page's own window buttons. Without WebKitGTK the page opens in the browser.
8. `cargo test --release -p claude-nonstop-notch --test budget -- --nocapture` on a real computer. Above all: is the moving icon within 30 ms?
