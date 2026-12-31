# The design

`screens/` shows how it must look. `source/` has the exact values behind each picture. Account names, numbers and times are made up.

| Picture | Source | Shows |
|---|---|---|
| `app-1-lines-globe` | `Main.dc.html` | Main screen with the globe |
| `app-2-lines-timer` | `Main.dc.html` | The same with the timer |
| `app-3-sessions` | `Sessions.dc.html` | Chats: bring here, merge |
| `app-4-apps` | `Apps.dc.html` | Connected apps and connectors |
| `app-5-settings-notch` | `Settings.dc.html` | Notch and widget settings |
| `app-6-settings-general` | `Settings.dc.html` | General settings |
| `app-7-settings-models` | `Settings.dc.html` | Models and apps |
| `notch-1-states` | `NotchStates.dc.html` | Every state, size and situation |
| `notch-2-on-desktop` | `NotchDesktop.dc.html` | Closed, with nothing under it |
| `notch-3-over-an-app` | `NotchDesktop.dc.html` | Shrunk to a line over a window |
| `notch-4-open-over-an-app` | `NotchDesktop.dc.html` | Open panel over a window |
| `notch-5-open-panel-all-states` | `Panel.dc.html` | Open panel in all five states |
| `widget-1-taskbar` | `TaskbarDesktop.dc.html` | Windows taskbar widget with its panel |
| `widget-2-each-system` | `TaskbarSystems.dc.html` | Windows, macOS, Linux, and the three looks |

## Reading the source files

They come from a design tool and don't run in a browser alone. Each has normal HTML with inline styles, then a script at the end whose `renderVals()` fills the `{{ names }}`. `<sc-if>` is a condition, `<sc-for>` a loop, `<dc-import>` places another file.

`Main.dc.html` is long because it includes the map data for the globe. Use `code/globe.js` instead of reading that part.

## Ready to use

- `icons/`: the five state icons. The colour in each file is the sharp layer.
- `code/notch-shape.js`: the notch outline for any size and edge
- `code/cable.js`, `code/globe.js`, `code/land.js`: the cable, and the globe with its map
- `fonts/`: Archivo with variable weight and width, under the SIL Open Font License. Web files for the page, and one TTF for the notch
