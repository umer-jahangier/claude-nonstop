---
name: claude-nonstop
description: Black glass, white words and one orange light. A window for the lines that keep a coding agent working, with one cable plugged into the line in use.
colors:
  orange: "#ff7a1a"
  orange-hover: "#ff9a4d"
  orange-text: "#ff9a4d"
  orange-text-light: "#a84300"
  on-orange: "#000000"
  text: "#ffffff"
  text-2: "#d8d0c9"
  text-3: "#cfc7c0"
  text-light: "#1b120d"
  text-2-light: "#54483f"
  window: "rgba(7, 5, 4, 0.7)"
  window-light: "rgba(255, 249, 244, 0.78)"
  card: "rgba(255, 255, 255, 0.065)"
  card-edge: "rgba(255, 255, 255, 0.12)"
  button: "rgba(255, 255, 255, 0.11)"
  selected: "rgba(255, 255, 255, 0.2)"
  field: "rgba(0, 0, 0, 0.35)"
  track: "rgba(255, 255, 255, 0.16)"
  meter: "#e9e2db"
  picked: "rgba(255, 122, 26, 0.17)"
typography:
  family: "Archivo, Helvetica Neue, Arial, sans-serif"
  hero: { size: "2.5rem", weight: 680, width: "114%", line: 1.08, tracking: "-0.02em" }
  title: { size: "1.75rem", weight: 680, width: "112%", line: 1.15 }
  heading: { size: "1.0625rem", weight: 660, line: 1.3 }
  name: { size: "0.875rem", weight: 620 }
  body: { size: "0.875rem", weight: 400, line: 1.4 }
  small: { size: "0.8125rem", weight: 400 }
rounded:
  window: "20px"
  card: "18px"
  dialog: "20px"
  menu: "14px"
  control: "11px"
  button: "10px"
  selected: "8px"
sizes:
  bar: "58px"
  button: "40px"
  button-small: "34px"
  switch: "40px by 23px"
  meter: "6px, 4px in the list"
  line: "61px"
  setting: "58px"
---

# Design system: claude-nonstop

The pictures are in `native/design/screens`, with exact values in `native/design/source`. The page is `src/ui/index.html`. The notch, its panel and the taskbar widget are drawn by `native/core`; their rules are in `native/spec/notch.md` and `native/spec/widget.md`.

## Overview

A sheet of black glass. The desktop shows through it, blurred. On it lie cards of slightly lighter glass, white words, and one colour: orange, for the line in use, for what's switched on, and for the one button that matters most on a screen. In a browser there is no desktop behind the page, so it brings a dusk of its own: near black with three soft glows of brown.

Two objects have a body. A woven cable runs from a socket on the top card to the port of the line in use, and can be pulled out and plugged in elsewhere. A globe of dots shows each request as a light that travels from this computer to the service. The same dots move into a timer that counts down to the next reset.

## Colours

Black, white and orange, and nothing else. No green, red or blue: those belong to the notch, its panel and the widget, where they say what Claude is doing. A test reads every colour in the page and fails on another hue.

- **Orange** fills the main button (black words on it), switches that are on, the meters of the line in use, and the frame of a chosen picture. As text it's a little lighter on black and much darker on light, so it stays readable.
- **White** for names and headings, `text-2` for what explains them, `text-3` for footnotes. All three reach 4.5 to 1 with a white window behind the glass.
- **What's wrong is said in words**: "Back 7:00 PM", "Sign in again", "Not accepted". Errors carry an orange sign and a sentence. There's no colour to learn.

Light is the same layout in light tones: cards of white glass on cream, dark brown words, the same orange.

## Type

Archivo, a variable font, served by the gateway itself. Wide and heavy for the name of the line in use and for titles, normal for everything else. Numbers that change have figures of equal width. The mono font is only for addresses, keys and commands.

## Layout

- The bar at the top: name, the four screens in the middle, the window's buttons at the right when there's a window. In a browser that corner stays empty, and says "Reconnecting…" when it has to.
- **Lines**: the top card, the list, and at the side Activity and Usage comes back. 84 px at the left are the cable's.
- **Sessions**: one table and a bar under it for merging.
- **Apps**: the apps at the left, their connectors at the right.
- **Settings**: three sections in a column at the left. The first shows its choices in a small picture of a desktop.
- Below 900 px the screens' names take a line of their own, and columns go under each other. Below 760 px a line's meters go under its name. Below 560 px dialogs come up from the bottom edge.

## Pieces

- **Card**: 18 px corners, a thin light edge, brighter along the top. Rows inside are divided by one-pixel lines.
- **Button**: 40 high (34 small), glass with a thin edge. One orange button per screen or dialog.
- **Choice of a few**: a dark groove with the chosen one in lighter glass. Arrow keys move the choice.
- **Pictures to choose from**: black tiles, the chosen one framed in orange.
- **Switch**: 40 by 23, orange when on.
- **Meter**: what's left, never what's used. Orange for the line in use, off-white for the others.
- **Menu and dialog**: nearly opaque dark glass over a dimmed page. A line's menu starts with who it is and what it has used.
- **Short message**: a pill under the bar, for a few seconds, longer for errors.

## Movement

One spring (0.42 s, no overshoot) for everything that moves by itself. Only a cable that was thrown may bounce. What leaves, leaves faster than it came. The globe and the cable draw nothing while nothing moves, and nothing at all while the page can't be seen. The timer counts once a second, only while it's on the screen.

With reduced motion the cable is a still curve, the globe and timer change at once, and no light travels. With reduced transparency, menus and dialogs are solid. With more contrast, edges and second-level text become plain white or black.

## Rules

- Say it in words first. A colour or a shape may repeat it, never replace it.
- One orange button at a time.
- Nothing comes from another server: no font, script, picture or style.
- Every control works with the keyboard and has a name a screen reader can say.
- Plain sentences: what happened, whether it fixes itself, and what to do if it doesn't. Technical text goes to the log.
