---
name: Gibbon
description: A native Git client for macOS with warm dark grounds and a gold accent.
colors:
  siamang-ground: "#171512"
  siamang-sidebar: "#0F0E0C"
  siamang-raised: "#221F1B"
  siamang-border: "#35302A"
  face-ring-text: "#F2EDE4"
  face-ring-muted: "#A69D90"
  golden-cheek: "#F2AE3D"
  golden-cheek-ink: "#1C1305"
  amber-selection: "#45351B"
  paper-ground: "#FFFFFF"
  paper-sidebar: "#F5F0E7"
  paper-border: "#DDD5C8"
  ink-text: "#1E1A14"
  ink-muted: "#6B6255"
  golden-cheek-deep: "#A05E00"
  amber-selection-light: "#F8DDA8"
  status-red: "#F26D6D"
  status-green: "#5CCB8A"
  status-yellow: "#E9CD5B"
  status-blue: "#62B6F2"
typography:
  title:
    fontFamily: "Inter, SF Pro, system-ui"
    fontSize: "22px"
    fontWeight: 600
  body:
    fontFamily: "Inter, SF Pro, system-ui"
    fontSize: "13px"
    fontWeight: 400
  small:
    fontFamily: "Inter, SF Pro, system-ui"
    fontSize: "12px"
    fontWeight: 400
  caption:
    fontFamily: "Inter, SF Pro, system-ui"
    fontSize: "11px"
    fontWeight: 600
  code:
    fontFamily: "JetBrains Mono, SF Mono, monospace"
    fontSize: "12px"
    fontWeight: 400
rounded:
  sm: "4px"
  md: "6px"
  lg: "8px"
components:
  button-primary:
    backgroundColor: "{colors.golden-cheek}"
    textColor: "{colors.golden-cheek-ink}"
    rounded: "{rounded.md}"
    height: "2rem"
  button-secondary:
    backgroundColor: "{colors.siamang-raised}"
    textColor: "{colors.face-ring-text}"
    rounded: "{rounded.md}"
    height: "2rem"
  button-quiet:
    textColor: "{colors.face-ring-text}"
    rounded: "{rounded.md}"
    height: "2rem"
  row-selected:
    backgroundColor: "{colors.amber-selection}"
    textColor: "{colors.face-ring-text}"
    rounded: "{rounded.md}"
  card:
    backgroundColor: "{colors.siamang-raised}"
    rounded: "{rounded.lg}"
    padding: "12px"
---

# Design System: Gibbon

> Draft of 2026-12-15, written from the code (`src/theme.rs`,
> `src/app/hover.rs`, `src/app/mod.rs`) without an interview. The name of
> the North Star and the color names are proposals.

## Overview

**Creative North Star: "The Canopy at Dusk"**

Gibbon is a dense, quiet workbench: warm black grounds, cream text and
one gold accent, like a gibbon in the canopy at dusk. The interface
stays out of the way of the history and the diffs, and gold marks only
what is chosen or what acts.

The look is native and calm. It does not use gradients, glass or big
shadows. Layers differ by a small step of warm gray, and lines are thin
borders.

**Key Characteristics:**
- Warm near-black grounds in dark mode, white and parchment in light.
- One accent, gold, for the selection, the main button and focus.
- Compact rows: History and the sidebar show many items at once.
- Status colors (red, green, yellow, blue) keep their meaning only.

## Colors

The palette takes the colors of gibbons. Each of the other schemes
(Indigo, Canopy, Lagoon, Orchid) keeps the luminance of each Gibbon color
and changes only its hue.

### Primary
- **Golden Cheek** (#F2AE3D): the accent in dark mode. The main button,
  the selected segment, the focus ring, links and the caret.
- **Golden Cheek Deep** (#A05E00): the accent in light mode, darker so
  that gold text stays readable on white.

### Neutral
- **Siamang Ground** (#171512): the ground of the views in dark mode.
- **Siamang Sidebar** (#0F0E0C): the sidebar, one step darker.
- **Siamang Raised** (#221F1B): cards, dialogs and outline buttons.
- **Siamang Border** (#35302A): all thin borders in dark mode.
- **Face Ring Text** (#F2EDE4) and **Face Ring Muted** (#A69D90): text
  and secondary text in dark mode.
- **Amber Selection** (#45351B / #F8DDA8): the selected row.
- **Paper Ground**, **Paper Sidebar**, **Paper Border**, **Ink Text** and
  **Ink Muted**: the same roles in light mode.

### Named Rules
**The One Gold Rule.** Gold means "chosen" or "the main action". A view
has one filled gold button at most.

**The Contrast Floor Rule.** Text, muted text, code comments and the
accent keep 4.5:1 or more on their grounds. A test in `src/theme.rs`
checks each scheme.

## Typography

**Interface font:** Inter by default (SF Pro and six other choices in
Settings). **Code font:** JetBrains Mono by default (SF Mono and six
others).

### Hierarchy
- **Title** (600, 22 px at the default size): the welcome screen only.
- **Body** (400, 13 px = 1 rem): rows, fields and buttons.
- **Small** (400, 12 px): details under a row, hints.
- **Caption** (600 for section labels, 11 px): section labels in capitals,
  counts, badges, the status bar.
- **Code** (400, 12 px): diffs, blame, SHAs follow the code size.

All interface steps are rems (`text_steps` in `src/app/mod.rs`), so they
grow with "Interface text" in Settings. Code follows "Code text".

## Layout

- A tab is a sidebar (250 px by default) and the view beside it, in
  resizable splits whose sizes the settings keep.
- Rows are 28 px in the sidebar, 30 px in History and 34 px in Activity.
- The minimum window is 900 × 560. Below 560 px of width the diff header
  and the hunk lines use icons in the place of words, and the Author
  column of History shrinks to the avatar.
- ⌘\ hides the sidebar.

## Elevation & Depth

Flat, with tonal layers. The sidebar is one step darker than the ground,
cards and dialogs one step lighter. Dialogs and the palette dim the
window behind them (black at 40 % in dark, 30 % in light). There are no
decorative shadows.

## Shapes

- **Small** (4 px): badges, chips, swatches.
- **Medium** (6 px): buttons, fields, rows, segmented controls.
- **Large** (8 px): cards and dialogs.
- Pills, counts and avatars are round.

## Components

**Buttons** come in three roles (`src/app/hover.rs`):
- **Primary**: filled gold, 2 rem high, one per view or dialog.
- **Secondary**: outline on the raised gray, beside the main action.
- **Quiet**: text with an icon, for the actions of a row or a header.
  The icon tells at rest that it is a button.
- **Quiet danger**: a quiet button with a red icon whose text turns red
  under the pointer, for discard and drop. A separator keeps it apart
  from staging.

**Rows** have a hover fill that shows at once and fades out in 120 ms.
The selected row has the amber selection. The row that the keyboard acts
on has a 1 px ring in the accent while its list has the focus.

**Cards** (Agents) are raised, 8 px corners, with the buttons at the
bottom edge.

**Dialogs** have a title, a muted body whose details are a second,
smaller paragraph, and Cancel beside a confirm button: red for an action
that loses work, gold for a safe one.

**Segmented controls** are a pill of the border color with the chosen
segment in gold.

## Do's and Don'ts

### Do:
- **Do** use `primary`, `secondary`, `quiet` and `quiet_danger` for every
  button, with the same role for the same action in each view.
- **Do** use the text steps (`text::CAPTION`, `SMALL`, `BODY`, `TITLE`)
  and the radius tokens (`RADIUS_SM`, `RADIUS_MD`, `RADIUS_LG`).
- **Do** keep ref names on one line in dialog text.
- **Do** check a change at 900 × 560 and with "Interface text" at 15.

### Don't:
- **Don't** add a second filled gold button to a view.
- **Don't** use red for a safe action, such as a Restore that Activity can
  undo.
- **Don't** write `text_size(px(..))` or a radius in pixels for interface
  elements.
- **Don't** add gradients, glass or decorative shadows.
