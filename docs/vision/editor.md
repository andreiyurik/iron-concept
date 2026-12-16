---
status: draft
type: vision
---

# The Visual Editor

What the screen editors of other SCADA products do, what engineers say about
them, and what IRON's editor sets out to be. The decision is
[ADR 0044](../decisions/0044-a-web-editor-of-edit-operations.md); the first
two phases are specified in
[visual-system.md](../specs/visual-system.md#layer-3--visual-editor). Only
the Phase 0 prototype is built ([its measurement](#phase-0--the-prototype));
every other statement about IRON's editor is a design intention or a
**target**, and the product ideas below are ideas and UX patterns only — no
vendor code or graphics.

## What the leaders do

Research of 2026-12-15. `V` = read on the cited page; `U` = unverified (a
search snippet or memory); `—` = not found. Cells are short on purpose.

| Product | Canvas and templates | Binding | Faceplates | Storage and Git | Editor platform | Simulation in editor |
|---|---|---|---|---|---|---|
| [Ignition](https://docs.inductiveautomation.com/docs/8.3/tutorials/version-control-guide.md) | container types; templates with parameters (V) | tag, indirect `{1}` placeholders (V) | views as popups (U) | 8.3: files, some `.bin`, a generated signature (V) | Java desktop (U) | preview (U) |
| [WinCC Unified](https://docs.tia.siemens.cloud/r/en-us/v20/readme-wincc-unified/screens-and-screen-objects) | vector, SVG 1.2 Tiny (V) | dynamization with formulas (V) | typed, versioned types; popup limits (V/U) | TIA store; Git weak (U); a YAML path exists (V) | TIA Portal, Windows (U) | TIA simulator (U) |
| [AVEVA InTouch / OMI](https://community.aveva.com/heroes-hq/f/aveva-system-platform-and-omi/83417/guidelines-or-documentation-on-converting-an-intouch-for-system-platform-application-to-omi) | Industrial Graphics; asset templates (U) | reference binding (U) | symbol wizard (U) | Galaxy DB, binary (U) | Windows IDE (U) | limited (U) |
| [zenon](https://www.copadata.com/en/zenon-characteristics/ergonomics-in-engineering-improves-efficiency/) | Smart Objects with substitution rules (V) | variable linking (V) | screens as templates (U) | XML export, schema undocumented (U) | Windows Editor (U) | sync with running Runtime (U) |
| [FactoryTalk Optix](https://help.optix.cloud.rockwellautomation.com/1.4.1.7/en/creating-projects/projects/Projects-source-format.html) | object types (U) | dynamic links (U) | object types (U) | YAML and C# text (V) | Windows Studio (U) | emulator (U) |
| [ICONICS GENESIS64](https://documentation.iconics.com/v10.98/Content/Apps/GWX/Smart_Symbols_Section.htm) | Smart Symbols; display templates (V) | Smart Properties (V) | smart symbols (V) | `.gdfx`, database (U) | Windows desktop (U) | run mode (U) |
| [VTScada](https://vtscada.com/?p=178) | Idea Studio; widgets, parameterised pages (V) | link to a tag (V) | parameterised pages (V) | text source files (U) | Windows desktop (V, partial) | — |
| [MasterSCADA 4D](https://habr.com/ru/post/487400) | HMI library; screen templates (V, names only) | drag a variable onto a window (V, names only) | — | format not found | Windows IDE; browser runtime (V) | — |
| [Alpha.Platform](https://www.automiq.ru/products/alpha-platform/) | mnemonics, object model (V) | — | — | — | — | — |
| TRACE MODE | nothing verified | — | — | — | — | — |
| [SIMP Light 5](https://isup.ru/upload/pdf-zhurnala/2024/6/135_139_Simplight.pdf) | vector; shape templates (V, vendor article) | expressions on shapes (V) | — | built-in DB (V) | editor location unstated | — |
| [FUXA](https://github.com/frangoteam/FUXA) | modified svg-edit, minified (V) | side panel (V) | SVG widgets | view as JSON with the SVG as a string (V) | web, Angular (V) | none found |
| [Rapid SCADA 6](https://rapidscada.net/docs/en/latest/configuration/mimic-diagrams) | web Mimic Editor; `.mim` with view arguments (V) | property-binding list with JS (V) | faceplates (V) | files; Git not documented | web, same host as Webstation (V) | not found |
| [Scada-LTS](https://github.com/SCADA-LTS/Scada-LTS/wiki/Synoptic-Panel-%5BSVG%5D) | Inkscape SVG, alpha (V) | element-id naming convention (V) | — | DB; SVG file | web (Vue) | none |

Recurring pain points, each with its source (all read on the page unless
marked):

1. **Diff noise from generated or binary parts.** Ignition 8.3: "The problem
   is that it contains a generated signature. This will never be git-friendly."
   ([forum](https://forum.inductiveautomation.com/t/ignition-8-3-and-git-friendliness-remaining-challenges/114257)).
   A zenon user asks for an XML editor that reads zenon's own exports
   ([thread](https://selfservice.copadata.com/portal/en/community/topic/xml-editor-that-works-with-zenon-exported-files)).
2. **Mass instantiation is by hand.** A zenon user with 300 inverters plans
   thousands of CSV variables, then mapping to Smart Objects
   ([thread](https://selfservice.copadata.com/portal/en/community/topic/how-to-create-and-configure-hundreds-of-smart-objects)).
3. **Reusable objects lose their parameters.** Ungrouping a symbol destroys
   its Smart Properties in ICONICS
   ([docs](https://documentation.iconics.com/v10.98/Content/Apps/GWX/Smart_Symbols_Section.htm));
   templates are frozen on a display and cannot be edited in place
   ([docs](https://documentation.iconics.com/v10.98/Content/Apps/GWX/GWX10001015_Templates.htm)).
4. **Faceplate parameter passing is awkward.** WinCC Unified passes interface
   properties by script from outside a faceplate
   ([docs](https://docs.tia.siemens.cloud/r/en-us/v20/readme-wincc-unified/screens-and-screen-objects)).
5. **Editor stability on large views.** "There are definite annoyances with
   more frequent Perspective designer crashes"
   ([forum](https://forum.inductiveautomation.com/t/perspective-vs-vision/69028)).
6. **No automatic migration between generations.** "There's no option to
   convert a whole InTouch application to an OMI application"
   ([community](https://community.aveva.com/heroes-hq/f/aveva-system-platform-and-omi/83417/guidelines-or-documentation-on-converting-an-intouch-for-system-platform-application-to-omi)).
7. **A closed or minified editor core.** FUXA's editor source was not
   published ([issue 91](https://github.com/frangoteam/FUXA/issues/91)); its
   editor can persist a corrupted view on a view switch
   ([issue 2481](https://github.com/frangoteam/FUXA/issues/2481)).
8. **No way to bind a part of an imported SVG.**
   ([FUXA issue 789](https://github.com/frangoteam/FUXA/issues/789));
   Scada-LTS solves it with an id naming convention.
9. **Editing is local.** Rapid SCADA's web editor needs the web station and
   the administrator on one machine
   ([docs](https://rapidscada.net/docs/en/latest/configuration/mimic-diagrams));
   Optix Studio, ICONICS, zenon, and VTScada editors are Windows desktop (mostly U).
10. **Thin documentation.** MasterSCADA 4D: "Everything the developer has in
    2019 is a 28-page programming guide" (a tool-translated 2019 review,
    [Habr](https://habr.com/ru/post/469407)).

What the leaders do well, for contrast: Optix keeps a project as YAML and C#
text under version control by default (V), Ignition 8.3 moves toward
human-readable files ("the trend throughout Ignition is towards human
readable/diffable formats on disk", V), and zenon instantiates a whole
template with its variables and links in one step (V).

**What was verified and what was not.** Reddit, PLCtalk, SiePortal, and the
AVEVA and Rockwell documentation were unreachable, so engineer sentiment
rests on vendor-community and GitHub threads and a few forum quotes, not on
a survey. The CIS products have almost no verified evidence (a 2019 review,
vendor articles, help-index topic names; TRACE MODE and Alpha internals
nothing). No canvas engine publishes a benchmark at 500 to 5,000 elements.
svg-edit's serializer behaviour and Tauri's WebKitGTK performance were not
verified. Where a cell says `U` it is a search summary or memory.

## Engines and native options considered

Read 2026-12-15 from the npm registry, GitHub, and each project's README; a
last release is a date, `—` is not researched.

| Option | Licence | Last release | Disqualifying fact |
|---|---|---|---|
| maxGraph | Apache-2.0 | 0.25.2, 2026-11-20 | owns an mxGraph model; SVG is an export |
| svg-edit | MIT (the npm package has an LGPL dependency) | 7.5.0, 2026-12-07 | re-serializes through its own canvas; fidelity unverified |
| Svelte Flow | MIT | 2.1.0, 2026-12-10 | its own node and edge arrays; it does not read an SVG |
| JointJS | MPL-2.0 | 4.3.5, 2026-12-02 | its own JSON graph |
| tldraw | proprietary for production | 5.7.0, 2026-12-02 | needs a licence key; React |
| Excalidraw | MIT | 0.18.1, 2026-04-20 | React; its own scene |
| Moveable | MIT | 0.53.0, 2023-12-03 | no release since 2023; one maintainer |
| libavoid-js | LGPL-2.1 | 0.5.0, 2026-11-26 | LGPL in a bundled WASM blob; one maintainer |
| elkjs | EPL-2.0 | 0.12.2, 2026-11-25 | a layout engine, not an interactive router |
| egui and wgpu, native | reference projects Apache-2.0 | egui 0.38.0, 2026-12-01; wgpu 31.0.1, 2026-12-05 | the two reference projects are about 0.46M and 1.3M lines of Rust, with forked egui and winit; breaking upstream releases every few months; resvg differs from browsers in text |
| Tauri 2 | — | 2.13.1, 2026-12-12 | installers, signing, and a WebKitGTK surface (performance unverified) for no present need |

## Principles of IRON's editor

Each answers a pain point above.

- **GUI and text are equal: every action is a clean diff.** The file is the
  document, and a gesture changes only the bytes it names (1, 7). A person
  editing the file in a text editor, an agent, and the GUI all meet in Git.
- **A short commissioning path.** Probe, tags, and a first mimic without
  leaving `iron dev` (2).
- **The simulator is in the editor.** The mimic runs on simulated values
  while it is edited, so a binding is seen working without a plant. No
  sourced pain point here: the leaders' editors offer a preview or run mode
  (mostly U), and this is our judgement.
- **A binding is validated before anything is written.** A bad tag or type
  is shown on the element as it is chosen, with the validator that
  `iron validate` uses.
- **Editing needs a valid file.** A mimic that does not validate is not
  opened for editing: the editor shows its diagnostics with `file:line`
  and the last valid mimic, read-only, until the file is fixed in text.
- **One template mechanism.** Device types carry the symbol, the tags, and
  the faceplate; an object is never defined twice (3, 4).
- **Agents use the same operations.** An external agent designs a screen
  with exactly what the GUI uses; no LLM runs inside IRON (7).
- **Part of an SVG is addressable** by `id` or position, so any element of
  an imported drawing can be bound (8).
- **ISA-101 by default.** Grey normal state, color for the abnormal
  ([REQ-VIS-006](../specs/visual-system.md)); the symbol set is our own.
- **A browser, not a desktop application.** The editor runs where `iron dev`
  runs, on a workstation, remotely, or on a tablet (9).

## Four engineer scenarios

`today` = works now; `P1`..`P3` = the phase that makes it possible
([the phases](#the-mvp-and-the-phases)).

**A new site.**
1. `iron new` from a template, `iron dev` — today.
2. Read the field device with `iron probe`, import the IO list with
   `iron generate` — today.
3. Draw the picture in Inkscape or Figma, or have an AI draw it — today.
4. Bind each element to a tag from a searchable picker — P1 (today: type
   `data-iron-*` by hand, run `iron validate`).
5. See live simulated values in the editor — P1 (today: save, look at the
   Mimics screen).
6. Review the changes against Git HEAD and commit — P1 (today: `git diff`).

**Changing a tag.**
1. Open the mimic, select the element — P1.
2. Pick another tag; a type mismatch is shown on the element, nothing
   written — P1 (today: edit the text, read `iron validate`).
3. Undo, if wrong — P1.
4. Read the one-line diff — P1.

**Building a pump station screen.**
1. Place the pump as an instance of its device type; its symbol and its
   faceplate come from the type — P2.
2. Place a tank and a valve from the ISA-101 symbol set — P3.
3. Join them with pipes that route themselves — P3.
4. Move, resize, align, copy, group, order — P1, built in its canvas part.

**Commissioning.**
1. `iron probe` the device; tags are written — today.
2. `iron generate mimic` lays out an area from the hierarchy and types — P2.
3. Toggle to run mode and compare live values with the simulator — P1.
4. Walk the field verification checklist — specified, not built
   ([field-verification.md](../specs/field-verification.md)).

## The MVP and the phases

Only P0 and P1 are normative now; P2 and later are written with the phase
that builds them.

The order follows what engineers spend their time on. Most of a SCADA
screen is placed equipment, not drawing; IRON's difference from the
leaders is objects from device types, derived faceplates, and generated
mimics, not the canvas; free drawing is where an own editor is most
expensive and Inkscape already exists; and an engineer who does not edit
YAML cannot reach a mimic without a way to enter tags. So objects come
before drawing, and drawing stays deliberately small.

| Phase | Scope |
|---|---|
| **P0 prototype** | One lossless edit and one editor route, to confirm the choice before the large work |
| **P1 bind (MVP)** | Every binding attribute of the [binding contract](../specs/visual-system.md#binding-contract) from a panel, validated before anything is written, with diagnostics on the element; move, resize, delete, align, snap to grid, and (brought forward from P3) copy and paste, grouping, order, and a small insert set of text, rectangle, ellipse, and line; undo and redo; keyboard operation; an edit/run toggle with live simulated values; a changes view (the textual diff against Git HEAD) |
| **P2 objects** | Device types built (specified, not built: `REQ-TYP-001 unit pending`); a type's symbol; placing an instance on a mimic; derived faceplates; `iron generate mimic`, completing probe → tags → generated mimic. A tag table — a grid like a spreadsheet for tags, alarms, and commands, writing through the same edit operations — specified with P2 |
| **P3 draw** | Deliberately minimal: basic shapes, text, pipes with an own orthogonal router, placing the symbol set from a palette (built: the Objects tab; what remains is the pipe router, and from P2 instances of device types). The set itself, drawn from scratch under Apache-2.0 in the style of ISA-101 (copied from no vendor and not from FUXA), was pulled forward and is built ([the standard symbol library](../specs/visual-system.md#the-standard-symbol-library)). No free path editing: complex artwork stays in Inkscape or Figma, and opening and binding such a file remains a first-class path under [ADR 0043](../decisions/0043-svg-mimics-are-validated-not-cleaned.md)'s allowlist |
| **P4** | A visual before/after diff against a Git revision; tablet polish; localisation of the editor's strings |

**Every phase after P0 starts with an engineer test.** Three to five
automation engineers perform that phase's core task unaided on the previous
phase's build; what they stumble on changes the plan before the phase is
built. What each test measures, the primary measure included, is in
[editor-ux.md](editor-ux.md#what-the-engineer-tests-measure).

| Phase | Entry task | On the build of |
|---|---|---|
| P1 | bind a tag to an element of the example mimic and move it | P0 |
| P2 | from an empty project, reach a first bound, live screen of a probed device | P1 |
| P3 | draw a small station (tank, pump, pipe) and bind it | P2 |
| P4 | review a colleague's mimic change before committing it | P3 |

The `edit` operation (CLI `iron edit`, MCP `edit`) arrives with the first
phase that builds it ([agent-interface.md](../specs/agent-interface.md)).

## Phase 0 — the prototype

Two tasks, to confirm the choice before the large work:

1. **A lossless `set`.** Setting one attribute on a mimic in `iron-core`,
   with conformance vectors, byte-for-byte on `examples/pump_station`, behind
   the injected dev endpoint with the stale-hash refusal.
2. **An edit route.** It selects an element, binds `data-iron-tag` from a
   searchable tag picker with dry-run validation, drags one element, and
   undoes it. A Playwright test asserts the working-tree diff is exactly the
   one changed line. Drag frame time is measured on generated 500- and
   2,000-element mimics and published with its environment.

Exit criteria, all four needed:

- the round trip is byte-exact;
- every gesture's diff is one line (or the lines it names);
- the drag frame time meets a stated **target** — 16 ms at 500 elements and
  at 2,000 elements, on Chromium on a 4-core x86_64 laptop with integrated
  graphics — or the ADR is revisited; the same drag on a tablet is
  measured and reported, with no target yet;
- Playwright can drive every step.

If any fails, the ADR is revisited and the owner decides.

### Phase 0 measurement

A **measurement** of one machine on 2026-12-15 and 16, not a performance claim.
`ui/measure/plant.ts` writes a temporary project of 50 simulated tags (40
`sine` numbers, 10 `cycle` bools, all at one `scan_rate`) and a 1600 × 900
mimic of 500 or 2,000 bound elements (value texts, colour-mapped rects,
class-switched circles); `ui/measure/drag.spec.ts` opens it in the editor
under `iron dev`, selects one circle, and drags it through 240 pointer
moves in Edit mode while values update. Frame time is the interval between
`requestAnimationFrame` callbacks during the drag; the edit request is the
resource timing of the one writing `POST /api/v1/dev/edits`; release to
answered runs from `pointerup` to that answer. `ui/measure/ready.spec.ts`
nudges one element 20 times, on the pump station and on the 500-element
mimic, and times each from the key press that commits it to its answer and
to the editor being ready for the next gesture (defined below).
`ui/measure/screen.spec.ts` watches the operator's mimic screen on the same
2,000-element mimic for 5 s with no gesture. With `IRON_MEASURE_TRACE=1` the
drag and the screen record a Chromium trace and add the renderer main
thread's work per frame: scripting, style and layout, and paint. Run them with
`cd ui && IRON_BIN=../target/release/iron npx playwright test --config playwright.measure.config.ts`
(`IRON_MEASURE_SCAN_RATE` sets the load, default `100ms`); they are not
part of the CI suite.

Environment: 11th Gen Intel Core i7-1185G7 @ 3.00 GHz, 4 cores, 8 threads,
Iris Xe integrated graphics, 31 GiB; Omarchy (Arch-based) Linux
7.3.6-17-omarchy x86_64; Playwright 1.65.2's Chromium 159.0.8154.6
headless shell, without GPU compositing; UI production build, `iron`
release build; viewport 1600 × 1000. The machine was shared with other
work, and its load average is given with each table. "vsync" is the
headless shell's default 60 Hz frame pacing, so no interval below 16.7 ms
can be observed and 16.7 ms means every refresh was met; "uncapped" adds
`--disable-frame-rate-limit --disable-gpu-vsync`, where an interval is the
work of one frame.

Drag frame time, one run per row, on 2026-12-15 and 16 at a load average
of 4.5 to 7, with the frame-batched renderer and the page sized in pixels
(below), before the in-place apply of
[ADR 0046](../decisions/0046-a-mimic-change-is-applied-in-place.md), so
the last two columns time a write that the file watcher then applied:

| Elements | Tag updates | Frames | Median, p95 (vsync) | Over 20 ms | Median, p95 (uncapped) | Edit request | Release to answered | 16 ms **target** |
|---|---|---|---|---|---|---|---|---|
| 500 | 50 tags every 100 ms | 242 | 16.7, 16.8 ms | 0 | 10.7, 17.7 ms | 7.8 ms | 14.0 ms | met in this run at the 60 Hz cadence |
| 500 | 50 tags every 1 s | 242 | 16.7, 16.7 ms | 0 | 16.8, 17.7 ms | 8.9 ms | 13.4 ms | met in this run at the 60 Hz cadence |
| 2,000 | 50 tags every 100 ms | 486 | 16.7, 33.3 ms | 27 | 14.4, 17.7 ms | 26.6 ms | 106.6 ms | **missed** at p95 in this run |
| 2,000 | 50 tags every 1 s | 260 | 16.7, 16.7 ms | 0 | 14.9, 17.7 ms | 23.9 ms | 26.8 ms | met in this run at the 60 Hz cadence |
| 2,000 | withheld from the page | 345 | 16.7, 16.7 ms | 1 | 16.8, 17.7 ms | 54.7 ms | 65.7 ms | met in this run at the 60 Hz cadence |
| 2,000, operator's screen, no drag | 50 tags every 100 ms | 285 | 16.7, 16.8 ms | 11 | 17.3, 17.5 ms | — | — | met in this run at the 60 Hz cadence |

The first measurement of 2026-12-15, before those two changes, had the
2,000-element drag at 33.4, 66.7 ms (vsync) with 497 of 668 frames over
20 ms, and blamed the value patches. A trace of that drag (uncapped, 50
tags every 100 ms) put the renderer main thread's work per frame at 32.1 ms
of scripting, 39.0 ms of style and layout, and 12.7 ms of paint; in one run
with both changes at a load of 5.5 it was 2.0, 4.3, and 4.5 ms, and the
operator's screen went from 2.5, 1.1, 0.9 ms to 1.7, 0.9, 0.7 ms. The trace
showed the cause: a value patch inside the mimic forced 0.1 ms of layout,
but a changed value in the editor's tag browser forced 22 to 38 ms,
because the editor fitted its page to the free space with container query
units (`cqw`, `cqh`), and every layout of the editor then laid out the
whole 2,000-element drawing and its 2,000 overlay marks again. The page is
now sized in pixels from a `ResizeObserver` on the free space, and the
same change forces 1.9 ms. The shared `Mimic` renderer also indexes its
bound elements by tag, applies the changes of one animation frame in one
pass, and writes only the values that differ; on the loaded machine its
own share was not separable from the noise.

A write is now applied in place before the request answers, and the page
patches the elements an attribute edit names instead of drawing the mimic
again ([ADR 0046](../decisions/0046-a-mimic-change-is-applied-in-place.md));
before, from its answer, the socket closed after a median 602 ms and the
page was live again 107 ms later, so the editor could not act for a median
709 ms (worst 851 ms) after each write. **Ready** is the moment the
editor's status returns to "All changes written": the answer has arrived
and its patch, or its redraw, and the overlay's measurement have run, so
the next gesture writes at once. Measured on 2026-12-16 with the in-place
apply but before the two changes above, at a load average of 8 to 13; the
500-element mimic with its 50 tags every 100 ms, the pump station with its
own simulation; two runs each, no socket closed in any:

| Gesture | Mimic | Answered, median (worst) | Ready, median (worst) | 100 ms **target** |
|---|---|---|---|---|
| 20 nudges | `examples/pump_station`, 20 elements | 6.0, 4.4 ms (13.9, 7.7 ms) | 12.3, 12.8 ms (18.2, 20.2 ms) | met in these runs |
| 20 nudges | 500 elements | 20.3, 14.1 ms (81.5, 51.5 ms) | 101.4, 71.9 ms (215.6, 132.5 ms) | missed: the median of one run, the worst of both |
| one drag | 500 elements | edit request 16.2, 12.7 ms | 42.0, 38.8 ms | met in these runs |
| one drag | 2,000, tag updates withheld | edit request 64.5, 50.8 ms | 198.8, 154.1 ms | missed in these runs |

On the drag the patch removed the redraw: release to ready at 500
elements was 153 ms with it. Both tables were re-run once on the rebased
code at a load average of 14 to 17: every row was slower than above and
the 2,000-element drag at 50 tags every 100 ms timed out, while a probe of
the same build still forced 2.4 ms of layout for a changed tag-browser
value; those figures measure the load, not the editor, and are not
published. A run of both tables on an otherwise idle machine is owed.

At 500 elements, and at 2,000 with updates every 1 s, the 16 ms target was
met at the 60 Hz cadence; at 2,000 elements with updates every 100 ms it
was missed at p95 in the table's run (27 of 486 frames over 20 ms), and
what dominates then is paint and layout of the frames that carry value
changes, about 4 ms each, not script. "Met" is unproven for a headed
browser on the GPU and for a tablet, neither measured; the tablet
measurement the exit criteria ask for is still owed. The owner decides
whether the remaining misses revisit ADR 0044 or are answered in P1.

## Phase 1 — progress

P1 is built in two parts, both built: **the canvas** (selecting,
arranging, and navigating the drawing) and **the bindings** (the binding
table, creating an element from a tag or a command, a new mimic, the
session's changes). Their behaviour is the design of
[editor-ux.md](editor-ux.md), and what changed from it while building is
recorded there.

Brought forward from P3: a small insert set — a text, a rectangle, an
ellipse, and a line, drawn by click-drag on the grid in ink-following
paint — and fill, stroke, stroke-width, and font-size fields, because an
editor in which one cannot add a label is not usable. Paths and pipes stay in P3; the symbol set, built, is placed from the Objects tab
([editor-ux.md](editor-ux.md)).

Still owed by P1:

- the changes view against Git HEAD: the server reads no Git, so the view
  built compares the file with the text this editing session opened; the
  diff against HEAD needs Git access the server does not have, and stays
  `git diff` until it is designed with P1's remainder or P4's visual diff;
- the engineer test below;
- the tablet measurement and a run of both measurement tables on an idle
  machine ([Phase 0](#phase-0-measurement)).

The owner chose to build P1 before the engineer test its entry criterion
asks for ([the phases](#the-mvp-and-the-phases)): no automation engineer
has yet performed "bind a tag to an element of the example mimic and move
it" on the P0 build, so that test is still owed, and its findings may change
what P1 built.

Not measured: the canvas's frame time and release to ready; the targets of
[editor-ux.md](editor-ux.md#responsiveness) hold as targets only.
