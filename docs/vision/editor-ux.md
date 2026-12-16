---
status: draft
type: vision
---

# Editor UX

The design brief of IRON's editor ([editor.md](editor.md)), and the
patterns of existing editors it adopts, adapts, or rejects, so an
automation engineer does not relearn from zero. The Phase 0 prototype built
a slice of it ([visual-system.md](../specs/visual-system.md#layer-3--visual-editor)
says which); every other row is a design intention. Patterns only: no
vendor screenshots, icons, or text.

![The editor in Edit mode on the pump-station mimic, light theme, 1600 × 900](../assets/screenshots/editor-wide.png)

The editor as built, at 1600 × 900, in Edit mode on the 640 × 320 pump-station example with one element selected and its binding table open; dark: [editor-wide-dark.png](../assets/screenshots/editor-wide-dark.png). **The screenshots are the reference for the layout**; the design sketches that stood here showed the Phase 0 arrangement and are retired. From top to bottom: a compact header of one 48 px row (the way back to the Mimics screen, the mimic's name, Edit and Run, the "Simulated" badge, Undo and Redo, the write state, **Changes**, and the shortcuts list); a canvas toolbar (the insert tools, group and ungroup, Align and Order menus, duplicate and delete, the binding marks, the grid and its step, zoom); a left panel of 280 px with the tabs **Objects** (the symbol palette: a search over names and keywords, then collapsible categories of tiles drawn from the real symbols), **Structure** (the element tree) and **Tags** (tags and commands, with search); the page; an inspector of 328 px; a collapsible diagnostics panel; and a status bar (selection, pointer in page units, zoom, grid step, diagnostics). The inspector is never empty: with nothing selected it shows the page's title, size, and grid step with counts of elements, bound, unbound, and diagnostics; with a selection, the groups Identity, Binding, Geometry, and Style, each collapsible. More screenshots: the refused binding ([light](../assets/screenshots/editor.png), [dark](../assets/screenshots/editor-dark.png)); arranging, as built in P1: a multi-selection with handles ([light](../assets/screenshots/editor-select.png), [dark](../assets/screenshots/editor-select-dark.png)), guides while dragging ([light](../assets/screenshots/editor-guides.png), [dark](../assets/screenshots/editor-guides-dark.png)), the context menu ([light](../assets/screenshots/editor-menu.png), [dark](../assets/screenshots/editor-menu-dark.png)), zoomed in ([light](../assets/screenshots/editor-zoom.png), [dark](../assets/screenshots/editor-zoom-dark.png)); binding, as built in P1: a bool's state rows ([light](../assets/screenshots/editor-bool.png), [dark](../assets/screenshots/editor-bool-dark.png)), a value text's format builder ([light](../assets/screenshots/editor-format.png), [dark](../assets/screenshots/editor-format-dark.png)), a colour map's stops ([light](../assets/screenshots/editor-colours.png), [dark](../assets/screenshots/editor-colours-dark.png)), a command ([light](../assets/screenshots/editor-command.png), [dark](../assets/screenshots/editor-command-dark.png)), a dropped value text ([light](../assets/screenshots/editor-dropped-value.png), [dark](../assets/screenshots/editor-dropped-value-dark.png)) and state indicator ([light](../assets/screenshots/editor-dropped-state.png), [dark](../assets/screenshots/editor-dropped-state-dark.png)), the session's changes ([light](../assets/screenshots/editor-changes.png), [dark](../assets/screenshots/editor-changes-dark.png)), a project with no mimic ([light](../assets/screenshots/editor-new.png), [dark](../assets/screenshots/editor-new-dark.png)) and its new, empty page ([light](../assets/screenshots/editor-empty.png), [dark](../assets/screenshots/editor-empty-dark.png)).

## Coverage and method

Research of 2026-12-15 from vendor documentation. `V` = read on the cited
page; `U` = unverified (a snippet, a forum, or memory). Only Ignition's
shortcut table was read in full; VTScada, Rapid SCADA, ICONICS, and one
Optix page were read. Siemens: the WinCC Unified screen-editor structure
page, Getting Started (V18), faceplate tips (V20), the migration guide, the
HMI Template Suite and SiVArc manuals, and classic WinCC Getting Started
(V7.5, V8.0). **Not verified** for Siemens: the Comfort and Advanced
inspector and animations, classic Dynamic Dialog, grid, snap, nudge, any
keyboard shortcut, the align reference, how an invalid tag is shown, and
forums (403). zenon, AVEVA, most of Optix, FUXA's wiki, and the draw.io,
Figma, Inkscape, and Visio keys were not readable and are **not evidence**;
Reddit, PLCtalk, and SiePortal remain unread. "Siemens is the most
widespread" is the owner's premise: no market-share figure was found. WCAG 2.2 and
Nielsen are cited from the standard and the article, outside the vendor research, not re-read on the page.

Sources: Ignition [shortcuts](https://docs.inductiveautomation.com/docs/8.3/platform/designer/windows-linux-and-mac-keyboard-shortcuts.md), [Perspective designer](https://docs.inductiveautomation.com/docs/8.3/ignition-modules/perspective/perspective-designer-interface.md), [Vision designer](https://docs.inductiveautomation.com/docs/8.3/ignition-modules/vision/vision-designer-interface.md), [tag bindings](https://docs.inductiveautomation.com/docs/8.3/ignition-modules/perspective/bindings-in-perspective/tag-bindings-in-perspective.md), [components](https://docs.inductiveautomation.com/docs/8.3/ignition-modules/perspective/working-with-perspective-components.md);
[Optix links](https://help.optix.cloud.rockwellautomation.com/1.4.1.7/en/creating-projects/dynamic-links/Create-dynamic-links.html), [VTScada](https://www.vtscada.com/help/Content/D_DrawAndEdit/D_DrawWidgets.htm) (and its `Dev_BuildDisplay.htm` page), [Rapid SCADA](https://rapidscada.net/docs/en/latest/configuration/mimic-diagrams), [ICONICS](https://documentation.iconics.com/v10.98/Content/Apps/GWX/Dynamic_tab_in_GraphWorX_2D.htm);
Siemens [WinCC Unified readme](https://docs.tia.siemens.cloud/r/en-us/v20/readme-wincc-unified/screens-and-screen-objects), [Unified Getting Started V18, "GSU"](https://cache.industry.siemens.com/dl/files/335/109813335/att_1135753/v1/GettingStartedWCCUBeginnersenUS_en-US.pdf), [faceplate tips V20, "FPTT"](https://cache.industry.siemens.com/dl/files/366/109812366/att_1359372/v1/109812366_Unified_FaceplatesTT_en_V20_V8_en.pdf), [V17 webinar slides](https://assets.new.siemens.com/siemens/assets/api/uuid:20246010-a0d7-4c88-82d6-afec019d5273/v17-launch-webnar-wincc-unified-v17-highlight-innvovations.pdf), [SiVArc manual, "SIV"](https://cache.industry.siemens.com/dl/files/539/109764539/att_975704/v1/TIAPortalSivarcenUS_en-US.pdf), [classic WinCC Getting Started V7.5, "GS75"](https://cache.industry.siemens.com/dl/files/479/109762479/att_968505/v1/GettingStartedenUS_en-US.pdf), [Comfort-to-Unified guide, "C2U"](https://cache.industry.siemens.com/dl/files/002/109768002/att_1146559/v4/109768002_Guide_Comfort_to_UnifiedComfort_V40_DOC_en.pdf); page numbers are the PDFs' printed ones.

## Design principles

| Principle | The behaviour that proves it |
|---|---|
| Fewer concepts, not more features | Five nouns: mimic, element, tag, binding, diagnostic (P2 adds type and instance). No layers, styles, scripts, or resource library; a feature that needs a new noun is a design question first |
| One way to bind | Every binding of the selected element is a row of one binding table in the inspector. A drop on the canvas, a drop on a row, and the row's bind control all fill that table; no dialog opens, and nothing is typed as a script ([REQ-VIS-004](../specs/visual-system.md#layer-1--widget-dashboards): a computed value is a derived tag) |
| Nothing to save, everything undoable | A gesture is in the file when its answer arrives; there is no dirty marker and no Save button, and Ctrl+S only reports that every change is written. Ctrl+Z reverts any gesture, a deletion or a binding included; the exceptions are a file changed outside the editor and a step the server refuses or the file no longer matches: each clears the whole history, with the reason in text, rather than replay a step on a file it was not made for ([States](#states)) |
| The default result is already good | A dropped numeric tag becomes a value text with its unit and one decimal (`%.1f bar`), on the grid, in the mimic's font; a dropped bool becomes a state indicator with its true and false rows. The engineer adjusts; they do not design. Checked in the entry task: zero property edits to get a readable bound element |
| Errors where the mistake is, before anything is written | A refused edit is marked on the element, under its inspector row, and in the strip, with the code, `file:line`, and the validator's hint; the file is untouched ([REQ-VIS-024](../specs/visual-system.md#layer-3--visual-editor)) |
| Simulated values are always visible | Edit and Run both show live values from the simulator, and the header says so in text; an unbound element shows no invented value |
| The screen never lies | The fault and quality rules ([REQ-VIS-006](../specs/visual-system.md#layer-1--widget-dashboards), [REQ-VIS-013](../specs/visual-system.md#binding-contract)) hold in Edit mode; no handle, guide, or mark covers a quality text |

## The four core flows

`Does` → `Sees` → `Written` (to the mimic file). Steps are P1 unless marked;
from P2 a tag of a device-type instance drops as the type's symbol (device
types: [specified, not built](../specs/device-types.md), `REQ-TYP-001`).
Grouping into a `g`, order, and copy and paste were brought forward from P3
into P1's canvas part.

**First open of a project with no mimic.** Zero configuration: no screen
size, template, or connection to choose.

| # | Does | Sees | Written |
|---|---|---|---|
| 1 | opens the editor, from **New mimic** on the Mimics screen or the route `#/edit` | "No mimic yet: `config/mimics/` is empty" and one form: the name, defaulting to the first area's (`site` for the greenhouse example's tags) and checked on every key against the name grammar and the existing mimics, and the page, 1280 × 720 preselected among a few presets drawn to scale, or custom; from P2 also **Generate from the project** (`iron generate mimic`). A line: a drawing from Inkscape or Figma, saved as Plain SVG in `config/mimics/`, opens here. With no tags, a line names what creates them | nothing |
| 2 | presses **Create and open** | the empty page on the grid, a hint on it ("Drag a tag here for a finished, bound element"), the tree with its root, the inspector saying what the next step is (the next flow) | a dry run, then one `add` creating `config/mimics/site.svg`, written by the server: the `svg` root, its `viewBox`, a `title` ([REQ-CFG-019](../specs/config-lifecycle.md#edit-operations-on-a-mimic)) |

**Bind a tag by dragging it from the tag browser.**

| # | Does | Sees | Written |
|---|---|---|---|
| 1 | types `pres` into the tag browser | the list narrows on every key to `station.discharge_pressure · float32 · bar · 0.5`, matching path, name, and unit | nothing |
| 2 | drags the row over the page | a ghost of the element to be made (`0.5 bar`) follows the pointer on the grid; over a bindable element, that element gets the drop-target outline and a label naming it (`bind to circle /7/0`) | nothing |
| 3 | drops on empty page | a dashed ghost and the label "new value text for station.discharge_pressure · on the grid" while it hovers; on the drop, the element at the grid point under it, kept inside the page, selected, then its live value; the inspector shows the binding table of what it holds | a dry run, then one `add` of one group with an `id` from the tag path (`station_discharge_pressure`, made unique): the label from the tag's name and, right-aligned on a 240-unit row so readouts dropped one under another share their right edge, the value `text` with `data-iron-tag` and `data-iron-format="%.1f bar"` (`%d` for a whole-number type), bold; a bool is a state indicator instead: a lamp with `state-on` and `state-off` in an ink outline, its label, and a `data-iron-quality` text for [REQ-VIS-013](../specs/visual-system.md#binding-contract) (a value text names its own quality). A new mimic gets the examples' `sans-serif` 14 on the group |
| 3′ | or drops on an element | that element's binding table gains the row; for a bool, two rows, true and false | one `set` per attribute, in that element's opening tag |
| 3″ | or, by key, presses Enter on a focused tag | it binds to the selected element; with nothing selected, the default element appears at the centre of the visible page | as 3′ or 3 |
| 4 | presses Ctrl+Z | the element gone | the inverse `remove`; the file is back byte for byte |

Every route to a binding (a drop, the bind control's picker, Enter on a
tag, a drop on the tag row of the table) dry-runs the binding first and
writes only what validated; a click on a tag row highlights it, a double
click or Enter binds it. A dragged row shows the browser's own drag image;
over empty page a dashed ghost marks where the element lands; the element it
rests on is dry-run once the pointer has stayed on it for 250 ms (a
**target** value, so passing over elements sends nothing), and the drop
target's label adds the answer. A command dragged from the browser's
Commands tab lands as a button painted as the examples' are (a `#f3f4f6`
face, an ink outline, `#111827` text), or makes the element it is dropped on
send it.

**The binding table, as built.** One table per element, `When · Effect ·
Value`, under the tag row: a bool tag has a true and a false row per effect
(class, animate, visible), the row the live value selects shaded, its WHEN
in bold, and a `NOW` badge in text; a value text has its format row, with
decimals, the tag's unit, and the printf text side by side, and a preview
of the live value; a `rect` with numeric geometry has a fill row with its
direction and range, the range defaulting from the tag's; a numeric tag may
have a colour row with its stops (value, colour, at least two, ascending,
checked before anything is sent) and a strip with the live value marked; an
unbound text may show a tag's quality; a click row sends a command chosen
from a searchable list that shows its type, limits, and role, with a value
typed by the command and checked against its limits, and the note that Edit
mode never sends it. Only what the contract allows for the element and its
tag is offered ("add: + animate · + visible · + command"); what arrives
from the file is shown as it is, and a refusal is shown under its row, at
the element, and in the strip. Removing an effect removes its companion
attributes in the same request (a fill its range, a command its value,
unbinding a tag every effect that reads it). A group without bindings of its
own shows the tables of what it holds, so a freshly placed element is
edited without going in. A multi-selection shows one table, "mixed" where
the elements differ; a change is one request for all. Under it, the paint
of the element (fill, stroke, stroke-width, font-size) with swatches for
ink (`currentColor`), three greys, the button face, and none, and a free
value the server checks; a text's content is edited there or by a double
click on the page.

**Open item:** the colour map blends between stops, as the contract says;
Siemens' Range gives stepped colours. A stepped form is not in the binding
contract, and the editor writes none: whether the contract gains one is
decided with the engineer test.

**Move and align a group.**

| # | Does | Sees | Written |
|---|---|---|---|
| 1 | drags a marquee over RUN, STOP, and the pressure value | each element outlined, one dashed box around all three, with eight handles when every selected element has size attributes of its own (a rect, circle, ellipse, or line; here a group and a text have none, and the inspector says why); the inspector titled "3 elements", with only the fields they share, "mixed" where they differ | nothing |
| 2 | drags the selection | it follows the pointer on every frame; dashed guides at edges and centres aligned with other elements and the page, labelled with what they align (`centre to left · "RUN"`); the readout in tabular numerals; Shift locks the axis; snapping pulls within 6 screen pixels and Ctrl (Cmd) releases it | nothing during the drag |
| 3 | releases | the elements stay, pending until the answer | one request, only in the opening tags ([REQ-VIS-023](../specs/visual-system.md#layer-3--visual-editor)): an element with its own position (`x`/`y`, `cx`/`cy`, `x1`…`y2`, a `text`'s `x`/`y`) and no `transform` by `set` on the axes that changed; a `g`, `path`, `polyline`, or `polygon`, and an element that has a `transform` or a position that is not a plain number list, by `set` of `transform` to a leading `translate(dx dy)`, added before it, or its numbers updated when the transform already starts with one (`transform` is in the mimic allowlist) |
| 4 | clicks **Align top**, labelled "to selection" | the three share the selection's top edge | one request, one `set` per element that moved |
| 5 | presses Ctrl+Z | step 4 undone as one step | the inverse edits, one request |
| 6 | opens the binding table with the three selected | a value they share, "mixed" where they differ; a value set applies to all | one all-or-nothing request |

How arranging is written. Resize sets the element's own size attributes
(`x`, `y`, `width`, `height`; `cx`, `cy`, `r`; `rx`, `ry`; `x1`…`y2`), the
file's geometry and not the live one for a `data-iron-fill` rect, and never
below one grid step (one unit while the grid is hidden): a handle dragged
past the opposite edge stops there, nothing flips, and a typed size must be
above 0. A rect's `rx` and `ry` are kept, so its corners keep their radius.
A text, a path, a polygon, and a group have no handles, as resizing them
would need a `scale()` or rewritten points, a later decision. Z-order is the
element's place among its siblings, written as a `remove` and an `add` of
its own bytes in one request; group, ungroup, duplicate, paste, and delete
are `add`s and `remove`s of the elements' own bytes, ids made unique on paste
and duplicate (REQ-VIS-028). Paste goes into the parent of the selection, or
the root when nothing is selected; it sets on each pasted element the
inherited paint it had where it came from (a font only on what draws text),
says which inherited property it now takes from its new place, and brings
the definitions it refers to (`url(#…)`, `href="#…"`) into the target's
`defs`, or refuses with the missing id. Every one of them undoes in one step,
byte for byte: each `remove` is undone by an `add` placed exactly
([REQ-CFG-020](../specs/config-lifecycle.md#edit-operations-on-a-mimic)),
computed from the file's own text, and the editor names any answer that
differs from what it planned and builds that step's undo from the text as
written. Each undo and redo step carries the file hash it was made for and
is sent only while the open file has that hash. When the server refuses a
step, or the file no longer matches it, nothing is sent and the whole
history is cleared, with a notice naming the change, the diagnostic, and
that the earlier steps were discarded: a position-addressed step is never
replayed on a file it was not computed for. Keys pressed faster than the answers are
applied in order, each on what the one before left.

Hide and lock are the editor's, for the session, and are never written. A
locked element takes part in no change, and neither does anything that
holds one: a selected element is left out of every operation when it, a
group around it, or anything inside it is locked, and the notice names the
locked element. The tree still selects a locked element, the
inspector says it is locked, offers Unlock, and shows its fields read-only;
a selection holding locked and unlocked elements changes the unlocked ones
and says how many were left out; one holding only locked ones is refused
with the reason.

**Place a symbol and bind its slots.** The Objects tab; screenshots: [the palette](../assets/screenshots/editor-objects.png), [a search](../assets/screenshots/editor-objects-valve.png), [a symbol being dragged](../assets/screenshots/editor-objects-drag.png), [a placed pump with its slots](../assets/screenshots/editor-objects-placed.png), [a station assembled from the palette](../assets/screenshots/editor-assembled.png) (each also `-dark`).

| # | Does | Sees | Written |
|---|---|---|---|
| 1 | types `pump` in the palette search | the tiles that match by name or keyword; `MOV`, `VFD`, `valve` find their symbols | nothing |
| 2 | drags a tile onto the page, or presses Enter or double-clicks it | a ghost of the symbol's footprint follows the pointer, snapped to the grid; the new instance is selected | one `add` request: the library's `<g>` with a transform, ids under a free prefix such as `pump_centrifugal_1` |
| 3 | opens a slot row in the inspector's Binding group (`Running`, `Fault`, `Level`, `Value`, `Command`) | a picker listing only tags of the slot's kind; `Not bound` until chosen | nothing |
| 4 | chooses a tag, or drops a tag on the instance (one fitting slot binds at once, several open a small menu) | the dry-run answers first; a refusal is shown on the row and nothing is written | one request writing the attributes the manifest names for that slot |
| 5 | picks 50 %, 100 % or 200 % in Size | the instance scaled about its top left corner | one request rewriting the `transform` |

Rotation by quarter turns is not built: a turned instance needs its texts turned back, which is more than one attribute.

**A refused edit.**

| # | Does | Sees | Written |
|---|---|---|---|
| 1 | selects the pump circle, bound to the bool `pump_1.running`, opens its tag row's bind control, types `motor` | `pump_1.motor_current · float32 · A`; the highlighted candidate is dry-run, so the row shows the refusal before anything is chosen: `IRON-E114` "is not a bool tag, so it has no true/false to switch on" and its hint | nothing (dry run) |
| 2 | presses Enter anyway, or drops that tag on the circle | the circle marked refused (a dashed fault outline and the code as text); the row keeps `pump_1.running` with the diagnostic under it; the strip adds `IRON-E114 config/mimics/pump_station.svg:13:5`, the message, the requirement, the hint | nothing; the undo stack is unchanged |
| 3 | presses Esc, or follows the hint (a number is a value text) | the mark cleared; the strip keeps the entry until that element's next written edit | only the valid edit, if made |

## Visual language

The same product as the operator shell ([visual-system.md](../specs/visual-system.md#the-shell-and-its-screens)):
the custom properties and classes of `ui/src/app.css`, and no palette of its own; the controls come from the kit described under [the design system](#the-design-system).

| Concern | Rule | From the shell |
|---|---|---|
| Surfaces | panels on `--surface` with `--line` borders; the workspace `--bg`; the page `--surface` with a `--line` edge, so what lies outside the `viewBox` is visibly outside | `.panel`, `--radius`, `--radius-sm` |
| Hue | neutral greys for all chrome, plus the one accent for interactive emphasis; `--fault` only for diagnostics and refused or broken bindings, with an icon and text ([REQ-VIS-027](../specs/visual-system.md#layer-3--visual-editor)); a status is never accent-coloured: "bound" is a neutral badge; `--p1`..`--p4` only where the shell already shows priorities, the alarm banner; light and dark from `prefers-color-scheme` | `--fault`, `--p1`..`--p4`, the two `:root` blocks |
| Type | `--font-sans`; panels at `--text-sm`, section labels as `.subheading`; tag paths, codes, and `file:line` in `--font-mono`, as the dev overlay and faceplate show them; tabular numerals everywhere, coordinates and live values included | `--text-xs`..`--text-value`; `body` sets `tabular-nums` |
| Density | the 4 px spacing steps; controls 24 px (dense panels), 32 px, or 40 px high | `--space-1`..`--space-6`, `button`, `input` |
| Selection | a 1 px `--text` outline with a 1 px `--surface` halo, so it reads on light and dark paint; a multi-selection adds a dashed box around all; 8 px square handles (`--surface` fill, `--text` stroke), round at a line's two ends; a locked element's outline is dashed; the selected tree row: the accent wash with a 2 px accent bar. A click selects the outermost group under the point; a second click, or Enter, goes one level in, Shift+Enter one out; Shift- or Ctrl-click adds or removes; a drag on empty page draws a marquee that selects what it touches; a locked element passes the click to what lies under it | `Nav` `aria-current` |
| Hover | a 1 px dashed `--muted` outline on the canvas, around what a click would select; `--surface-2` behind a list row; cursors: move over a movable selection, the resize direction on a handle, grab while Space is held, not-allowed when read-only | `Nav` `a:hover` |
| Focus | the shell's 2 px ring (`--focus`: the accent in engineering chrome, `--text` elsewhere), offset 2 px, on every control and on the focused element; order: header → structure → tags → page → inspector → status bar, F6 and Shift+F6 cycling regions ([the shortcut map](#the-shortcut-map)) | `:focus-visible` |
| Icon-only controls | the align buttons and every other icon-only control carry an accessible name and a tooltip with the same words | |
| Drop target, guides | a drop target: a 2 px `--text` outline and a text label naming the element; a guide: a 1 px dashed `--muted` line with a distance readout in `--text-xs` | |
| Bound, unbound, refused (Edit only) | bound: a small tag mark at the element's corner, `--muted`; unbound: no mark, or a dotted `--line` outline with "show unbound"; refused or broken: a dashed `--fault` outline and the code in text. Shape, line style, and text carry the state; colour is never alone | `.badge.fault`, `.badge.dashed` |
| Simulated | a neutral "Simulated" badge in the header, beside the Edit/Run control, whenever values come from the simulator | `Badge` of the kit |
| Motion | none carries meaning: only colour changes of a control ease over `--motion` (120 ms), and none under `prefers-reduced-motion`; a refused move returns at once; the mimic's own animation is off under `prefers-reduced-motion` too | `Mimic` styles |
| Touch | on a coarse pointer, handles and rows take a hit area of at least 44 × 44 CSS px while drawn at their size ([WCAG 2.2, 2.5.5](https://www.w3.org/TR/WCAG22/#target-size-enhanced)) | |

Decided while building P1's canvas, from the shell's tokens: handles,
guides, the marquee, and the page edge use `--text`, `--muted`, `--line`,
and `--surface` only; the grid is `--line` at 45 % opacity, drawn on whole
pixels, thinned when its lines would come closer than 8 px; on a coarse
pointer a handle is drawn 12 px with a 44 px hit area, and tree toggles,
tool buttons, and menu rows are 44 px. **Open items:** no token for a drop
target, a pending mark, or overlay stacking.

## The design system

The controls are our own Svelte components in `ui/src/lib/kit/`, reviewed in
the gallery at `#/kit` under `iron dev` ([light](../assets/screenshots/kit.png),
[dark](../assets/screenshots/kit-dark.png)), decided in
[ADR 0047](../decisions/0047-own-components-on-the-ix-visual-language-with-a-carbon-accent.md).

- **From iX.** The open community theme of the Siemens Industrial Experience
  design system, read from its published package: the 4 px grid, control
  heights, 2 and 4 px radii, the 12 and 14 px type scale at weights 400, 600
  and 700, control borders, hover, pressed, focus, and disabled anatomy, and a
  shadow on raised surfaces only.
- **The accent is IBM Carbon's blue**: `#0f62fe` on light, `#4589ff` on dark,
  with Carbon's hover and active steps. It may mark interactive emphasis in
  engineering chrome (the editor's primary button, selected tab or row, focus
  ring, selection handles, links) and on the login form, which shows no
  plant state and is not an operator screen. It may
  not appear on an operator screen, where hue means "abnormal"; alarm
  priority, fault, and mimic colours keep their own rules and are never the
  accent. The scope is `data-chrome="engineering"`; outside it the accent
  tokens are the grey text colour. Text and icons-as-text use `--accent-text`
  (Blue 70 on light, Blue 40 on dark), at least 4.5:1 on every surface; the
  primary button's fill alone is 2.78:1 against the dark `--surface-2`
  (3.24:1 on `--surface`), so it carries a 1 px Blue 50 border at 4.15:1 or
  more, and its white text is 5.0:1.
- **The operator's shell uses the same kit** — top bar, alarm banner,
  navigation, cards, tables, filters, confirm step, faceplate, mimics tabs,
  login — in the grey chrome: no accent, the alarm priorities and the one
  fault colour unchanged. Its primary button is the inverted text colour.
- **The font is unchanged**: the shell's stacks.
- **Licence.** Values and individual icons are MIT; no iX logo, name, brand
  theme, or font is used. The notices are in `ui/THIRD-PARTY.md`.

## States

Each designed; the invalid-mimic and stale rules are [api.md](../specs/api.md#the-iron-dev-editor)'s.

| State | What the engineer sees | What they can do |
|---|---|---|
| Empty | the first flow above | create, or (P2) generate |
| No tags | the tag browser says the project has no tags and names what creates them today: `iron generate tag`, `iron probe`, a text editor; and, from P2, the tag table | open and arrange a mimic; nothing to bind yet |
| Loading | the panel frames at once; "Opening pump_station.svg" in `--muted` on the page; no spinner; the tag browser usable | read and search; editing starts when text and hash have arrived |
| Stale file | the file changed outside the editor (a text editor, an agent): it is reloaded, a `.banner` names the file and says the undo stack is cleared; a gesture refused `stale_file` reverts its optimistic change and is named there | redo the gesture on the new text |
| Invalid mimic | the last valid mimic, read-only, with a "READ-ONLY" badge; the strip lists the diagnostics with `file:line`; edit controls disabled, the reason in text | fix the file in text; the editor reopens it when it validates |
| Applying | a written change is served when its answer arrives, the socket open ([ADR 0046](../decisions/0046-a-mimic-change-is-applied-in-place.md)); only when the files changed beyond mimics meanwhile, in another program, does `iron dev` restart the site and the socket reconnect: then the top bar and the header say "applying…", in `--muted`, never as a lost connection | keep working: a gesture made during a restart waits until the site is live again, up to 10 s, and is then dropped with the reason in text |
| Not connected | the top bar's connection state, as in the shell; the page read-only, "Not connected: nothing can be written" | wait, or restart `iron dev` |

## Responsiveness

All **targets**; P0 measured the first three ([the measurement](editor.md#phase-0-measurement)), the P1 build measures the search, each published with its environment.
Below about 0.1 s a response reads as immediate; at 1 s the wait is noticed ([Nielsen](https://www.nngroup.com/articles/response-times-3-important-limits/)).

| Interaction | **Target** |
|---|---|
| Drag, resize, marquee: the element follows the pointer, optimistically, with no request until release | the drag frame-time target of [Phase 0](editor.md#phase-0--the-prototype) |
| Release to written and answered (the pending mark clears) | 100 ms at 500 elements on the Phase 0 laptop; past 1 s the mark says "writing" in text |
| Release to ready for the next gesture: the change served and drawn, the socket open | 100 ms at 500 elements on the Phase 0 laptop: met for a drag, missed for a held nudge on a loaded machine ([the measurement](editor.md#phase-0-measurement)) |
| Tag browser and picker search; the dry run of the highlighted candidate | 100 ms per key with 10,000 tags in the project; 100 ms after the highlight settles |

## The catalogue

| Pattern | Who does it | IRON | Phase | Reason |
|---|---|---|---|---|
| Three regions: a left panel with tabs (the element tree, the tag browser), the canvas, a property inspector right, a diagnostics panel and a status bar below | Ignition, Rapid SCADA, VTScada (V) | adopt; panels fixed, docking rejected for now | P1 | the shared layout; docking is own code for little gain, revisit if engineers ask |
| A symbol palette: categories of tiles, search by name and keyword, drag or Enter to place | Ignition (component palette), VTScada, WinCC (graphics library) (V) | adopt: tiles drawn from the real SVG in the ink, a ghost of the footprint while dragging, slots named in words in the inspector | P3 | the shortest path from an empty page to a bound symbol |
| Drag a tag onto the canvas creates a bound element | Ignition (type chooser), VTScada (tag, then a filtered palette), WinCC Unified (an I/O field, GSU p.73) and classic WinCC (GS75 p.65) (V); Optix (U) | adopt: kind chosen by the tag's type (numeric: value text with format; bool: state indicator) | P1; type symbols P2 | the fastest bind; the type already says what to draw |
| Drop a tag on an element or on a property's value field | Ignition, Optix (V) | adopt, plus a bind control beside every bindable property that opens a searchable picker in place, with path completion | P1 | three routes to one binding |
| Chains of modal dialogs; script and expression bindings | Ignition (Edit Binding dialog with modes), Rapid SCADA (JS expression) (V) | reject | — | one expression language; a computed value is a derived tag (REQ-VIS-004) |
| A bound property is marked (bold, icon) | Ignition Vision, classic WinCC (icon and bold, GS75 p.58) (V); the Unified marker is not verified | adapt: an icon and weight, no hue; only a refused or broken binding uses the fault colour and names the diagnostic in text (REQ-VIS-027) | P1 | a broken binding cannot be written by the editor; it arises from text edits and is shown by the invalid-mimic rule in [api.md](../specs/api.md#the-iron-dev-editor) |
| Design and preview modes | Ignition (toolbar, F5) (V); WinCC starts a simulation from the device (GSU p.99-100) and has a tag simulator (GS75 p.89-91) (V) | adapt: one visible Edit/Run toggle; values are live from the simulator in both, labelled simulated | P1 | F5 is the browser's reload; the key is chosen in the prototype from those a page can handle, verified in Chromium and Firefox by Playwright |
| No Save command | VTScada: edits apply as made (V) | adopt: each gesture is already in the file; Ctrl+S only confirms | P1 | committing is Git's step |
| Undo that covers every change | Ignition's undo skips some edits (V) | adopt (inverse edits through the same operations) | P1 | the awkward case is the design's default |
| Alignment and distribution | Ignition (first-selected is the size reference) (V) | adopt, reference stated in the UI: the selection's bounding box for several elements, the canvas for one | P1 | answers the "relative to what" confusion users report ([forum](https://forum.inductiveautomation.com/t/alignment-is-relative-to-what/33277.md), V) |
| Snap to grid works with the grid hidden | Ignition Vision (V) | adopt the opposite: hidden grid, no snapping; step set in the UI | P1 | the verified misreading; Rapid SCADA's grid is an XML edit, not UI (V) |
| Edit one property across a multi-selection | not described in Ignition Perspective docs (V: absent) | adopt | P1 | common need, no documented precedent |
| Ungroup loses dynamization | WinCC Unified (readme, V) | by construction: a binding is an attribute of its own element; a group that carries a binding, a class, a style, or a transform other than a translate refuses to ungroup and says why; a translate and inherited paint are applied to each child exactly | P1 | grouping never moves or drops a binding |
| Mark unlinked widgets in the editor | VTScada: unlinked widgets show simulated values, an optional symbol (V); Optix: red broken, blue unresolved (V) | adopt: an Edit-mode overlay marks bound, unbound, and refused elements | P1 | a design-time state most editors do not show (Ignition Perspective: absent, V) |
| A dynamization cell per property: Tag, Script, or Expression; a tag has an evaluation type (Range, Multiple bits, Single bit) filling a table of condition rows, each with a colour | WinCC Unified (GSU p.54-57; readme) (V) | adapt, built: the inspector edits a binding as a small table. A bool tag shows two rows (true, false) writing `class-true` / `class-false`, `visible`, or `animate`; a numeric tag shows value-to-colour rows writing `data-iron-color-map`. Script and the scaling formula are rejected | P1 | one expression language, no implicit scaling, a computed value is a derived tag. Siemens' Range gives stepped colours while `color-map` interpolates; a stepped form is an open item ([the binding table](#the-four-core-flows)) |
| Drag a screen from the tree onto a screen creates a navigation button | WinCC Unified (GSU p.58-59) (V) | adopt as an idea; needs a navigation binding the contract does not have | P3 | specified with that phase |
| Inspector filter and a favourites list | WinCC Unified (GSU p.51) (V) | filter adopted, favourites rejected for now | P1 | filter is cheap; favourites are state to keep |
| Layers 0 to 31 with show and hide | WinCC Unified (C2U p.82) (V) | reject; the element tree shows the SVG's own groups, with show/hide and lock as editor-session state, never saved | P1 | revisit if engineers ask for layers |
| Objects parked in an invisible canvas area | WinCC Unified (structure page) (V) | do not copy; the element tree marks elements outside the `viewBox` | P1 | stray objects ship unseen |
| Faceplate types with versions, instances pinned to a version, an interface of tags, properties, and events; pop-up parameter limits | WinCC Unified (V17 slide 16; FPTT p.6-7, nesting p.8-9; readme) (V) | adapt: a device type is the typed component with an explicit interface (its params); history is Git; no per-instance pinning, a type change re-expands every instance and `iron validate` reports the full diff ([device-types.md](../specs/device-types.md)); the faceplate is derived, so pop-up parameter passing does not exist | P2 | reviewable in Git |
| Rule-based generation of screens from PLC block calls into layout fields, generated objects marked | SiVArc (SIV p.17-21) (V) | adapt: `iron generate mimic` lays out an area from the hierarchy and device types into a layout; no rule language (it would be a second mini-language); the result is an ordinary SVG written through the edit operations and owned by the engineer, a regeneration is a reviewable diff | P2 | our judgement that conventions can replace rules |
| A tag table to create and edit tags | WinCC tag table, the source of the tag drag (GSU p.73) and Configuration Studio, a tabular editor (GS75 p.90, name only) (V); Ignition's Tag Browser creates and edits tags (V) | adapt: a grid of tags, alarms, and commands writing through the same edit operations, specified with P2 | P2 | without it an engineer who does not edit YAML cannot create a tag |
| Per-screen object caps on panels | Unified Comfort Panel data page (V) | not applicable | — | IRON's own 500-plus figure is an unmeasured target ([editor.md](editor.md#phase-0--the-prototype)) |
| Layout containers (flex, breakpoint) | Ignition Perspective (V) | reject | — | a mimic is one coordinate SVG; responsive screens are Layer 1 dashboards |

## The shortcut map

Every key must also have a visible control (REQ-VIS-026). Browsers own several
keys (F5, Ctrl+W, Ctrl+T, Ctrl+N are unusable); every key below is verified in
Chromium and Firefox by Playwright in the prototype, and one that a page
cannot handle changes. `judgement` = our choice; `U` = unverified convention;
"shared" = shared among the editors read, not a standard.

| Action | IRON key | Shared by | Status |
|---|---|---|---|
| Undo, redo | Ctrl+Z; Ctrl+Y and Ctrl+Shift+Z | Ignition, VTScada: Ctrl+Z / Ctrl+Y (V); the alias (U) | shared; alias U |
| Copy, cut, paste | Ctrl+C / X / V | Ignition, VTScada (V) | shared |
| Place the focused palette tile | Enter (or double-click); arrows move between tiles, a letter goes to the search | IRON | judgement |
| Delete | Del | Ignition, VTScada (V) | shared |
| Select all | Ctrl+A | Ignition Vision, VTScada (V) | shared |
| Cancel, deselect | Esc (also disarms an insert tool) | Ignition, VTScada (V) | shared |
| Save (confirms only) | Ctrl+S | Ignition (V); VTScada has none | shared |
| Duplicate | Ctrl+D | Ignition (V); draw.io, Figma (U) | one verified |
| Rename (the element's `id`) | F2 | Ignition (V); VTScada uses F2 to align | one verified; collision |
| Nudge | arrows by one grid step (10 by default), one user unit while the grid is hidden; with nothing selected the arrows pan | Ignition, VTScada, Rapid SCADA (V) | shared; pan judgement |
| Nudge ten steps | Shift+arrows | VTScada (V); Ignition and Rapid SCADA resize with Shift+arrows | judgement: the editors split |
| Resize by key | Alt+arrows | VTScada (V); Ignition, Rapid SCADA differ | judgement |
| Constrain to an axis | Shift+drag | Ignition, VTScada (V) | shared |
| Group, ungroup | Ctrl+G, Ctrl+Shift+G | Ignition uses Alt+G / Alt+U and Ctrl+G for snap (V); the common key (U) | judgement; U; collides with Ignition Vision's snap to grid and with the browsers' find-next, which the page takes |
| Zoom | Ctrl+wheel and pinch around the pointer; + (or =) and − by step; Shift+1 fit, Shift+0 100 % | Ignition: Ctrl+wheel (V); Shift+1 and Shift+0 (U) | Ctrl+wheel one verified; keys judgement: Ctrl+plus and Ctrl+minus are the browsers' own zoom, so bare keys |
| Pan | Space+drag, middle-button drag, wheel and two-finger scroll (Shift+wheel sideways), arrows with nothing selected | the common canvas convention (U) | judgement |
| Z-order | Home to front, PgUp forward, PgDn backward, End to back, on the page only | Ignition: Home/End, PgUp/PgDn (V); VTScada: Ctrl+[ / ] (V) | one verified; in the tree Home and End keep selecting the first and last row |
| Grid shown and snapping | `#` | the common draw-program key (U) | judgement |
| Context menu | right-click, a long touch (500 ms), Shift+F10, the menu key | platform convention | shared |
| Hide, lock (editor only, never saved) | H, L | layer panels (U) | judgement |
| Into a group, out of it | Enter, Shift+Enter, on the page | the common canvas convention (U) | judgement |
| Release snapping while dragging | hold Ctrl (Cmd) | the editors split (U) | judgement: Shift and Alt are taken by axis and centre |
| Run / edit toggle | Ctrl+Enter (Cmd+Enter on a Mac) | Ignition F5 (V), unusable here | judgement: no browser reserves it, and "run" is its common meaning |
| Cycle regions | F6, Shift+F6 | the browsers' own pane key, which a page may take | judgement |
| Select in the element tree | Up, Down, Home, End | tree pattern | shared |
| Place a tag, or a command's button | Enter on it in the browser with nothing selected: in the middle of the visible page; with an element selected, Enter binds it | — | judgement |
| Insert a text, rectangle, ellipse, line | Enter on the tool's button: one of default size in the middle; a click arms it for a drag on the page | — | judgement |
| Edit a text | double-click it on the page, or its text field in the inspector; Enter writes, Esc cancels | draw programs (U) | judgement |
| Changes of the session | Enter on **Changes** in the header | — | judgement |
| List the shortcuts | `?`, or the help button in the header; Esc closes it and returns focus | — | judgement |

Every key of this map is verified by `ui/e2e/editor-keys.spec.ts`,
`ui/e2e/editor-layout.spec.ts` (the shortcuts list), and
`ui/e2e/editor-bindings-keys.spec.ts` in Chromium and Firefox, the latter
from an empty project to a bound screen and through every row of the
binding table: each reaches the page, the page takes it
(`preventDefault`), and it acts; Alt+arrows do not navigate back. On a Mac
Cmd stands for Ctrl; that Cmd+G and the rest act there is not verified.
Playwright sends keys to the page, not through a headed browser's own
menu, so a desktop browser or window manager that keeps a key for itself
is not ruled out by it. Align and distribute have no keys: they are reached
by Tab in the canvas toolbar's Align menu, and every action is also in the context menu,
opened from the page or from the toolbar's "More actions" button.
In a text input (the tag search, the picker) F6, Ctrl+Enter, and Ctrl+S
still act; Ctrl+Z, Ctrl+Y, and the arrows belong to the input. Esc during a
drag cancels the drag only: the element returns, nothing is sent, and the
selection stays; a lost pointer capture, a second pointer, or the window
losing focus cancel it the same way.

## What differs, and what not to copy

No choice is familiar to all: group, align, F5, z-order, Save, and
Shift+arrow split the editors (the map's last column), and so does the
binding affordance — an icon per property (Ignition), a drop on the value
field (Optix), a bindings list (Rapid SCADA), a Data Source button (ICONICS),
Link or Ctrl+L (VTScada). Marquee direction is documented only for Ignition.
Beyond the catalogue's rejections, do not copy a binding and a style both
driving one property, flagged only by a red name "which causes errors", or
a binding control disabled in preview
([Vision designer](https://docs.inductiveautomation.com/docs/8.3/ignition-modules/vision/vision-designer-interface.md),
[Perspective designer](https://docs.inductiveautomation.com/docs/8.3/ignition-modules/perspective/perspective-designer-interface.md), V).

## Where a Siemens engineer will find IRON different

Deliberate differences only; what IRON meets is in the catalogue rows citing
GSU, FPTT, SIV, and GS75. Scaling is a derived tag with an explicit
`scaling`, never a formula on a binding; no numbered layers (the SVG's
groups); no favourites; a navigation button by dragging a screen waits for
P3; a faceplate is not a versioned library type with pinned instances — Git
is the version, and a type change re-expands every instance (P2).

## What the engineer tests measure

Familiarity is a hypothesis until engineers use the editor. Before each
phase after P0, three to five automation engineers who know an editor above,
none of them IRON's authors, perform its [entry task](editor.md#the-mvp-and-the-phases)
on the previous build, unaided, thinking aloud.

| Measure | How it is taken |
|---|---|
| Time to a first bound, live screen | wall clock from opening the editor on an empty project to a live simulated value on an element the engineer bound; the primary measure |
| Unaided completion | per task: done, done after help (and which), not done |
| Hesitation | every pause to look for a control, every wrong first click, and every key tried that did nothing, with what the engineer expected |
| Refusals | each diagnostic met, and whether its hint alone led to the fix |

Results are published with the build commit, browser, and machine; a task
two engineers cannot finish unaided is redesigned and retested before its
phase is built. The primary measure gets a **target** once it was measured.
