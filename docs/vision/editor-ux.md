---
status: draft
type: vision
---

# Editor UX Patterns

How existing editors are operated, so an automation engineer does not relearn
from zero, and what IRON's editor ([editor.md](editor.md)) adopts, adapts, or
rejects. Nothing is built; every row is a design intention. Patterns only: no
vendor screenshots, icons, or text.

## Coverage and method

Research of 2026-12-15 from vendor documentation. `V` = read on the cited
page; `U` = unverified (a snippet, a forum, or memory). Only Ignition's
shortcut table was read in full. VTScada, Rapid SCADA, ICONICS, and one
Optix page were read. zenon, AVEVA, most of Optix, the WinCC Unified editor,
FUXA's wiki, and the draw.io, Figma, Inkscape, and Visio keys were not
readable and are **not evidence**; Reddit, PLCtalk, and SiePortal remain
unread. "Shared" below means shared among the editors read, not a standard.

Sources: [Ignition shortcuts](https://docs.inductiveautomation.com/docs/8.3/platform/designer/windows-linux-and-mac-keyboard-shortcuts.md),
[Perspective designer](https://docs.inductiveautomation.com/docs/8.3/ignition-modules/perspective/perspective-designer-interface.md),
[Vision designer](https://docs.inductiveautomation.com/docs/8.3/ignition-modules/vision/vision-designer-interface.md),
[Ignition tag bindings](https://docs.inductiveautomation.com/docs/8.3/ignition-modules/perspective/bindings-in-perspective/tag-bindings-in-perspective.md),
[Ignition components](https://docs.inductiveautomation.com/docs/8.3/ignition-modules/perspective/working-with-perspective-components.md),
[Optix links](https://help.optix.cloud.rockwellautomation.com/1.4.1.7/en/creating-projects/dynamic-links/Create-dynamic-links.html),
[VTScada](https://www.vtscada.com/help/Content/D_DrawAndEdit/D_DrawWidgets.htm)
(and its `Dev_BuildDisplay.htm` page),
[Rapid SCADA](https://rapidscada.net/docs/en/latest/configuration/mimic-diagrams),
[ICONICS](https://documentation.iconics.com/v10.98/Content/Apps/GWX/Dynamic_tab_in_GraphWorX_2D.htm),
[WinCC Unified](https://docs.tia.siemens.cloud/r/en-us/v20/readme-wincc-unified/screens-and-screen-objects).

## The layout

![The editor's four regions](../assets/editor-layout.svg)

## The catalogue

| Pattern | Who does it | IRON | Phase | Reason |
|---|---|---|---|---|
| Three panels: tree and tag browser left, canvas, searchable inspector right, diagnostics below | Ignition, Rapid SCADA, VTScada (V) | adopt; panels fixed, docking rejected for now | P1 | the shared layout; docking is own code for little gain, revisit if engineers ask |
| Drag a tag onto the canvas creates a bound element | Ignition (type chooser), VTScada (tag, then a filtered palette) (V); Optix (U) | adopt: kind chosen by the tag's type (numeric: value text with format; bool: state indicator) | P1; type symbols P3 | the fastest bind; the type already says what to draw |
| Drop a tag on an element or on a property's value field | Ignition, Optix (V) | adopt, plus a bind control beside every bindable property that opens a searchable picker in place, with path completion | P1 | three routes to one binding |
| Chains of modal dialogs; script and expression bindings | Ignition (Edit Binding dialog with modes), Rapid SCADA (JS expression) (V) | reject | — | one expression language; a computed value is a derived tag (REQ-VIS-004) |
| A bound property is marked (bold, icon) | Ignition Vision (V) | adapt: an icon and weight, no hue; only a refused or broken binding uses the fault colour and names the diagnostic in text (REQ-VIS-027) | P1 | a broken binding cannot be written by the editor; it arises from text edits and is shown by the invalid-mimic rule in [api.md](../specs/api.md#the-iron-dev-editor) |
| Design and preview modes | Ignition (toolbar, F5) (V) | adapt: one visible Edit/Run toggle; values are live from the simulator in both, labelled simulated | P1 | F5 is the browser's reload; the key is chosen in the prototype from those a page can handle, verified in Chromium and Firefox by Playwright |
| No Save command | VTScada: edits apply as made (V) | adopt: each gesture is already in the file; Ctrl+S only confirms | P1 | committing is Git's step |
| Undo that covers every change | Ignition's undo skips some edits (V) | adopt (inverse edits through the same operations) | P1 | the awkward case is the design's default |
| Alignment and distribution | Ignition (first-selected is the size reference) (V) | adopt, reference stated in the UI: the selection's bounding box for several elements, the canvas for one | P1 | answers the reported "relative to what" confusion |
| Snap to grid works with the grid hidden | Ignition Vision (V) | adopt the opposite: hidden grid, no snapping; step set in the UI | P1 | the verified misreading; Rapid SCADA's grid is an XML edit, not UI (V) |
| Edit one property across a multi-selection | not described in Ignition Perspective docs (V: absent) | adopt | P1 | common need, no documented precedent |
| Ungroup loses dynamization | WinCC Unified (V) | by construction: a binding is an attribute of its own element | P2 | grouping never moves or drops a binding |
| Mark unlinked widgets in the editor | VTScada: unlinked widgets show simulated values, an optional symbol (V); Optix: red broken, blue unresolved (V) | adopt: an Edit-mode overlay marks bound, unbound, and refused elements | P1 | a design-time state most editors do not show (Ignition Perspective: absent, V) |
| Layout containers (flex, breakpoint) | Ignition Perspective (V) | reject | — | a mimic is one coordinate SVG; responsive screens are Layer 1 dashboards |

## The shortcut map

Every key must also have a visible control (REQ-VIS-026). Browsers own several
keys (F5, Ctrl+W, Ctrl+T, Ctrl+N are unusable); every key below is verified in
Chromium and Firefox by Playwright in the prototype, and one that a page
cannot handle changes. `judgement` = our choice; `U` = unverified convention.

| Action | IRON key | Shared by | Status |
|---|---|---|---|
| Undo, redo | Ctrl+Z; Ctrl+Y and Ctrl+Shift+Z | Ignition, VTScada: Ctrl+Z / Ctrl+Y (V); the alias (U) | shared; alias U |
| Copy, cut, paste | Ctrl+C / X / V | Ignition, VTScada (V) | shared |
| Delete | Del | Ignition, VTScada (V) | shared |
| Select all | Ctrl+A | Ignition Vision, VTScada (V) | shared |
| Cancel, deselect | Esc | Ignition, VTScada (V) | shared |
| Save (confirms only) | Ctrl+S | Ignition (V); VTScada has none | shared |
| Duplicate | Ctrl+D | Ignition (V); draw.io, Figma (U) | one verified |
| Rename (the element's `id`) | F2 | Ignition (V); VTScada uses F2 to align | one verified; collision |
| Nudge | arrows by one grid step | Ignition, VTScada, Rapid SCADA (V) | shared |
| Nudge ten steps | Shift+arrows | VTScada (V); Ignition and Rapid SCADA resize with Shift+arrows | judgement: the editors split |
| Resize by key | Alt+arrows | VTScada (V); Ignition, Rapid SCADA differ | judgement |
| Constrain to an axis | Shift+drag | Ignition, VTScada (V) | shared |
| Group, ungroup | Ctrl+G, Ctrl+Shift+G | Ignition uses Alt+G / Alt+U and Ctrl+G for snap (V); the common key (U) | judgement; U |
| Zoom | Ctrl+wheel | Ignition (V) | one verified |
| Pan, zoom to fit, z-order | chosen in the prototype | no documented majority; z-order differs (Home/End, PgUp/PgDn in Ignition; Ctrl+[ / ] in VTScada) (V) | open |
| Run / edit toggle | chosen in the prototype | Ignition F5 (V), unusable here | open |

## What differs between editors

So no choice is familiar to all:

- Group key: Ignition Alt+G, Perspective has no group, the common key is Ctrl+G (U).
- Align: Ignition Alt+letters, VTScada F2 to F4, while F2 renames in Ignition.
- F5 previews in Ignition and matches height and width in VTScada.
- Z-order: Home/End/PgUp/PgDn (Ignition) against Ctrl+[ and Ctrl+] (VTScada).
- Save: explicit (Ignition) against none (VTScada).
- Shift+arrow: resize (Ignition, Rapid SCADA) against ten-step nudge (VTScada).
- The binding affordance: an icon per property (Ignition), a drop on the value field (Optix), a separate bindings list (Rapid SCADA), a ribbon Data Source button (ICONICS), a Link button or Ctrl+L (VTScada).
- Marquee direction (left to right selects contained, right to left selects touched) is documented only for Ignition.

## What not to copy

- Alignment whose reference is not obvious: users report it "sometimes works, sometimes not" ([forum](https://forum.inductiveautomation.com/t/alignment-is-relative-to-what/33277.md), V).
- A binding and a style both driving one property, flagged only by a red name "which causes errors" ([Vision designer](https://docs.inductiveautomation.com/docs/8.3/ignition-modules/vision/vision-designer-interface.md), V).
- Undo that skips some changes ([Perspective designer](https://docs.inductiveautomation.com/docs/8.3/ignition-modules/perspective/perspective-designer-interface.md), V).
- A binding control disabled in preview, and no documented design-time broken-binding state in Perspective (V: absent).
- Ungrouping that silently drops dynamization ([WinCC Unified](https://docs.tia.siemens.cloud/r/en-us/v20/readme-wincc-unified/screens-and-screen-objects), V).
- Snap to grid working while the grid is hidden; a grid set by editing XML ([Rapid SCADA](https://rapidscada.net/docs/en/latest/configuration/mimic-diagrams), V).
- No documented zoom-to-fit, pan key, or multi-selection property editing in Ignition Perspective (V: absent).

## Validation

All of this is a hypothesis about familiarity until people use it. After the
P0 prototype, three to five automation engineers who know at least one of
these editors perform the bind-and-move task unaided; where they stumble
changes this catalogue before P1 is built.
