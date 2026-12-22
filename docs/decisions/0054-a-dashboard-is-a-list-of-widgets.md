---
status: proposed
type: decision
---

# ADR 0054 — A dashboard is a list of widgets with widths in words, and an area is its own faceplate

## Context

The specification sketched `config/dashboards/` as a grid: `columns`, a
`position` and a `size` per widget, a nested `config`. Nobody had built it.
The file is written by a person or an agent without seeing the screen, read
in a diff, and shown on a control-room monitor and a tablet. A device type
also needs a screen for every instance, and a station needs to place it.

## Decision

- **A file is `title` and a flat list of widgets, in reading order**
  ([visual-system.md](../specs/visual-system.md#custom-dashboards)). `width`
  is one of five words with a default per widget; the page maps the words to
  columns by the width its container has, so a faceplate reflows inside a
  panel as a screen does in a window.
- **A widget composes what the shell already shows**: the tag card, the
  trend, the alarm table, the mimic, the command panel and the confirm step.
  A button is the only new component.
- **A faceplate is an area.** There is no template and no parameter to pass:
  an instance is an area, so its type's `dashboard:` expands to that area's
  dashboard, and `{ type: faceplate, area: pump_1 }` embeds it. The server
  and the page know nothing about types.
- **Buttons of one command are one widget.** `buttons` lists values with
  labels, so Start and Stop share a card and one line of state. The state's
  words come from a `status` widget of the same list only: words borrowed from
  another file could relabel a button past the equipment gate.
- **One level.** A dashboard that holds faceplates cannot be a faceplate, so
  there are no cycles and a reader opens at most two files.
- **`Dashboard::commands` is every command a screen reaches**, through its
  faceplates and mimics. A screen that reaches one is guarded whole, like a
  mimic with a button ([ADR 0052](0052-what-an-agent-may-change.md)); a
  type's screen is compared on each instance.
- **Dashboards are served whole, by one request**, and swapped in place under
  `iron dev` like mimics ([ADR 0046](0046-a-mimic-change-is-applied-in-place.md)).

## Alternatives

- **Rows and columns in the file.** Exact on one monitor and wrong on the
  next; inserting a widget renumbers the rest, which no diff survives well.
- **Views with parameters passed to them** (Ignition's embedded views).
  Needed when a template is not a plant object. Here every template is a
  device type, which already has parameters.
- **Expanding widgets in the page from the type.** The page would then need
  types, and validation could not point at the line that is wrong.
- **Grafana beside IRON for screens.** It has no command confirm step and no
  ISA-18.2 acknowledge, and its JSON is not written by hand.

## Trade-offs

- Rows end where the widths add up; a layout that needs a tall panel beside
  two short ones cannot be written, and an uneven row leaves empty space.
- A widget cannot be placed by a mouse, and a screen with exact geometry is
  a mimic.
- An instance changes its screen only by a whole file, not by an override.

## Revisit when

- A real site's screen cannot be laid out with five widths.
- The editor gains dashboards: it must edit the same list.
- A screen has to be shared by areas that are not instances of one type.
