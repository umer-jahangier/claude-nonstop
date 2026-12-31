# The taskbar widget

Pictures: `native/design/screens/widget-*.jpg`. Source: `TaskbarWidget.dc.html`, `TaskbarDesktop.dc.html`, `TaskbarSystems.dc.html`.

It is part of the notch program, not a second one. It uses the same drawing code, connection and panel.

## Looks

All are 40 high, with no background of their own.

| Look | Width | Contents |
|---|---|---|
| `duo` Icon and ring | 66 | State icon 17, gap 10, double ring 22 |
| `all` All accounts | 122 | Active line 24 (double), the others 15 (single), gap 6 |
| `one` One ring | 42 | Single ring 34 with a 14 px state icon inside |

"Show numbers" adds 38. No other text.

## Behaviour

- Click opens the panel above the taskbar, or the app if that is chosen in Settings.
- Right-click: the three looks, Show numbers, left or right side, turn it off.
- "Open when Claude needs you" opens the panel by itself when the state becomes needs. Never over full screen, and never taking focus. It closes after 10 seconds, or as soon as Claude has its answer.
- Here the panel is glass, not black: `rgba(9,6,5,.76)`, 28 px blur, radius 24, a white border at 16%.
- With both the notch and the widget on, needs and limit announce themselves in one place only: the notch.

## Windows

Windows 11 has no supported way to put a program inside the taskbar. So this is a small window of ours that sits over an empty part of it.

- Find the taskbar (`Shell_TrayWnd`) and its notification area. "Right" sits just left of that area. "Left" sits in the first gap from the left: the far left with centred buttons, right after them otherwise. Where the buttons are comes from the accessibility tree, the taskbar's own windows don't say it right.
- On a light taskbar it has a dark plate.
- The taskbar's buttons can grow into that space. Follow what's moved, shown, hidden and reordered (`EVENT_OBJECT_*`) for Explorer's taskbar thread only, and work out the free space again. If there is none, hide the widget and show a normal tray icon.
- Hide with the taskbar when it auto-hides, and in full screen. Come back after Explorer restarts (`TaskbarCreated`).
- Never put our window inside Explorer's or load code into it.
- Always offer the plain tray icon (`Shell_NotifyIcon`) as another choice. It is the only fully supported one.

Test: taskbar centred and left-aligned, 100, 150 and 200% scaling, a second monitor, auto-hide on, light theme, many open apps.

## macOS and Linux

Built as described; `macos-linux.md` has the rest.

- **macOS.** `NSStatusItem` in the menu bar. Fully supported, so this one is easy.
- **Linux.** A StatusNotifierItem works on KDE, and on GNOME with the AppIndicator extension. It can show only an icon, so render the `one` look into it.
