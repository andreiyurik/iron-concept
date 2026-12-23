---
status: draft
type: spec
depends-on: [tag-model, command-path, historian]
---

# Visual System

How IRON renders SCADA screens — from widget dashboards to full P&ID mnemonic
diagrams. Three layers, each serving a different user. All three are Svelte 5
components served from the `iron` binary
([ADR 0010](../decisions/0010-svelte-for-the-ui.md)); the visual editor is
design-time only and served only by `iron dev`.

A SCADA screen is not a web page: an operator must understand plant state in
two seconds by looking at the picture. The visual representation is a safety
tool.

## The three layers

```
Layer 3 — Visual editor (Svelte, iron dev only)     PROTOTYPE · Phase 0
  Selects, binds, and moves elements of a Layer 2 file with edit operations
  Output: the same SVG file, one clean diff per gesture

Layer 2 — SVG Mimics (one Svelte Mimic component)    RUNTIME · Phase 2
  Static SVG drawn in Inkscape/Figma/AI + reactive data binding

Layer 1 — Widget Dashboards (Svelte components)      RUNTIME · Phase 1
  Ready-made components listed in YAML
  Intended to cover most real-world screens
```

A single screen can combine all three. Rationale for one Svelte stack:
[ADR 0010](../decisions/0010-svelte-for-the-ui.md); why the server is not
rendering the UI any more: [ADR 0009](../decisions/0009-rust-for-the-server.md).

## Layer 1 — Widget dashboards

### Zero-config first: the auto-dashboard

A project with no `config/dashboards/` still has dashboards. IRON renders a
default screen per plant area from the tag specs alone: a card per tag,
grouped by the plant hierarchy. Convention over configuration, applied
to the screen itself:

- The auto-dashboard MUST require zero configuration and MUST render every
  tag of the area — nothing silently hidden. `REQ-VIS-001 unit`
- A dashboard YAML file *customizes*; it is never *required*. Creating
  `config/dashboards/reactor_01.yaml` replaces the auto-dashboard for that
  area; `iron generate dashboard reactor_01` writes the auto-layout out as a
  starting point for editing.
- Auto-dashboards contain display widgets only. Control widgets never appear
  without an explicit dashboard file — WRITE surfaces are always deliberate
  ([read-write-separation.md](read-write-separation.md)).

> **Status:** the auto-dashboard is a control-room shell served by
> `iron server` ([cli.md](cli.md#iron-server)) and built only on
> [api.md](api.md): the screens of [the shell](#the-shell-and-its-screens),
> a card per tag with its value, unit, a badge when its quality is not `GOOD` (`UNCERTAIN`,
> `BAD`, or unknown when the value lapsed or never arrived), a
> clock-suspect marker, and a sparkline of the last ten minutes drawn as
> steps; the alarm summary; the faceplate; uPlot trends; and the command
> panel whose rules show `AUTO` or an inverted `MANUAL`. Light and dark
> follow the browser's color scheme. An event screen, trend zoom and a
> marker for `UNCERTAIN` trend samples are not built. The sparkline is hand-drawn SVG, not uPlot:
> it has no axes. The operator's screens are built on the same design
> kit as the editor ([the design system](../vision/editor-ux.md#the-design-system)):
> its tokens, spacing, control heights, tables, buttons, fields, tabs and
> badges, in the grey chrome with no accent — hue on these screens still
> means abnormal. The UI's source, build, and embedding:
> [ADR 0022](../decisions/0022-ui-build-and-embedding.md).

### The shell and its screens

The auto-dashboard follows ISA-101 practice: a grey palette, color only
for the abnormal ([REQ-VIS-006](#layer-1--widget-dashboards)), dense
tabular numerals. Screens are reached by the URL hash, with no router
dependency.

- Every screen MUST keep a top bar — the site, the browser's clock with
  the clock-trust state (a count of tags whose samples are `clock_suspect`,
  or "samples trusted"), the connection state, and the user with role —
  and an alarm banner. The banner MUST show the count of outstanding
  alarms (annunciated and not `NORMAL`) by priority and the most urgent
  one, an unacknowledged alarm before an acknowledged one, then the
  higher priority, then the newer, and MUST link to the alarm summary.
  `REQ-VIS-015 integration`
- Navigation MUST reach the overview, one screen per area, the trends,
  the alarm summary, and the commands. The automatic area screen MUST
  render every tag of its area. `REQ-VIS-021 integration`
- The alarm summary MUST show for each alarm its time (`since`,
  [api.md](api.md#alarms)), priority, area and tag, description, the
  tag's value beside the alarm's limit, and its state in an operator's
  words, never the lifecycle code; MUST filter by priority and by area;
  and MUST acknowledge one alarm or every unacknowledged alarm that is
  visible, through the alarm endpoint, which holds the permission.
  `REQ-VIS-016 integration`
- Beside the button that acknowledges it, an alarm MUST show its
  `operator_action`, `cause`, and `consequence` when the project gives them,
  without a further press or a sideways scroll, in the alarm list and in a dashboard's
  alarm panel, down to a 768 px wide screen; a screen reader still reads the list as a table with its headings. `REQ-VIS-048 integration`
- Each priority MUST have a mark whose shape differs from every other's,
  so no priority depends on color alone. `REQ-VIS-017 integration`
- The trend screen MUST plot up to six tags over 10 minutes, 1 hour,
  8 hours, or 24 hours from `GET /api/v1/history` — raw items to one
  hour, one-minute rollups beyond — each held until its next sample, and
  MUST break the line at a `BAD` sample, a gap, or a `BAD` bucket instead
  of drawing through it. Normal pens are neutral and told apart by line
  style. `REQ-VIS-018 integration`
- Opening a tag MUST show a faceplate with its value and quality, a
  trend, its alarms with their limits and states, and the commands that
  name it as their command or feedback tag. Those commands MUST use the
  command panel's confirm step; the faceplate sends nothing itself.
  `REQ-VIS-019 integration`
- A tag's display name MUST be its last path segment in words, with
  acronyms and letter-digit codes in capitals (`co2` is `CO2`); the
  tag's `description` is shown beside it, because the tag model has no
  separate label ([tag-model.md](tag-model.md)). `REQ-VIS-020 unit`
- An area MUST have one name on every screen, in the navigation, headings,
  tables, and choices: the `title` of its dashboard, else its name in words
  (`pump_1` is `Pump 1`), also when the `title` only repeats the name.
  Areas, tags, commands, dashboards, and mimics MUST be listed with numbers
  in counting order, `pump_2` before `pump_10`. `REQ-VIS-055 integration`

### The `iron dev` overlay

Under `iron dev` the dashboard shows which configuration it runs
(`dev · configuration 2` in the header) and, while the saved files cannot
be applied, a panel above the dashboard — not a modal: the site keeps
running and stays visible beneath it.

- While the dev status ([api.md](api.md#iron-dev-status)) is not `ok`, the
  dashboard MUST show every diagnostic with its code, `file:line:col`, tag
  path, message, and `hint`, or the refusal's message, and say that the
  last valid configuration keeps running; when the status returns to `ok`
  the panel MUST disappear without a page reload. `REQ-VIS-005 integration`

### Custom dashboards

One file is one screen, `config/dashboards/<name>.yaml`; no project needs
one ([cli.md](cli.md)).

```yaml
title: Pump station
widgets:
  - { type: numeric, tag: station.tank_level }
  - { type: status, tag: pump_1.running, when_true: Running, when_false: Stopped }
  - { type: trend, tags: [station.tank_level, station.flow], span: 8h }
  - { type: faceplate, area: pump_1 }
  - { type: command_button, command: pump_1.run, buttons: [{ value: true, label: Start }, { value: false, label: Stop }] }
  - { type: alarm_panel, areas: [station], width: full }
```

| Widget | Fields (**required**) | Shows | Width |
|---|---|---|---|
| `numeric` | **`tag`** | a number's card: value, unit, quality, sparkline | `quarter` |
| `status` | **`tag`**, `when_true`, `when_false` | a bool's card, in words if given | `quarter` |
| `trend` | **`tags`** (1 to 6), `span`: `10m`, `1h` (default), `8h`, `24h` | the tags' history, following the clock | `half` |
| `alarm_panel` | `areas` | outstanding alarms of those areas, else of the site, with acknowledge | `full` |
| `mimic` | **`mimic`** | a drawing of `config/mimics/`, its buttons included | `full` |
| `faceplate` | **`area`** | that area's own screen, inside a panel | `half` |
| `command_button` | **`command`**, **`buttons`**: `[{ value, label }]` | one card with a button per value, and the state of the command's feedback tag | `quarter` |
| `setpoint` | **`command`** | the command's control: its value field, limits, feedback, rules | `half` |
| `heading`, `text` | **`text`** | a section title; a note | `full` |

Every widget but `heading` takes `width`, and every one but `heading` and
`text` takes `title`.

- A dashboard MUST hold only `title` and `widgets`, a list of at least one
  widget of the table with the fields and values of its row; anything else
  MUST be an error at its line (IRON-E160, an unknown field IRON-E003).
  `REQ-VIS-033 unit`
- A tag a widget shows MUST exist and fit it — a `status` takes a bool tag,
  a `numeric` any other (IRON-E161). `REQ-VIS-034 unit`
- An `area` and a `mimic` a widget names MUST exist, and a faceplate MUST
  NOT hold another faceplate (IRON-E163). `REQ-VIS-035 unit`
- Widgets flow in the order written; `width` is `quarter`, `third`, `half`,
  `two_thirds`, or `full`, never a pixel or a position. The grid MUST follow
  the width it has, not the window's: narrower than 56rem, `quarter` and
  `third` take half a row and the rest a whole one; narrower than 26rem,
  every widget takes a row. `REQ-VIS-036 integration`
- A dashboard named like an area MUST be that area's screen in place of the
  automatic one, with one link to every tag of the area; any other is a
  screen of its own in the navigation. `REQ-VIS-037 integration`
- A faceplate MUST show the area's dashboard, or its automatic cards when it
  has none, and link to the area's screen. `REQ-VIS-038 integration`
- A control widget MUST open the command confirm step, which shows the value
  to be written with its unit beside any label, and send nothing before it is
  confirmed. Two buttons of a card MUST NOT send one value (IRON-E160). It
  MUST be disabled, saying why, for a user the
  command does not allow, where commands are off, and while the server's
  list of commands cannot be read. The buttons of a mimic follow the same
  rule. An open question MUST close when its screen is left.
  `REQ-VIS-039 integration`
- The confirm step MUST say that the command writes to the device, and in a
  simulation, that it writes to the simulator. A page that the server has not
  told which it is says device. `REQ-VIS-056 integration`
- Under `iron dev` a saved dashboard MUST show without a page reload and
  without a site restart; one that does not validate MUST leave the last
  valid one shown. A reload that fails is retried, and its message goes when
  one succeeds. `REQ-VIS-040 integration`

- A control on a dashboard MUST name itself by its `title`, or a readable
  form of the command's path, and give the feedback tag's state in the words
  of a `status` widget in the same list, else as value and unit, a bool as On or Off. Paths of
  tags, commands, and rules and the conditions of rules stay on the Commands
  screen, which a `setpoint` links to. A widget whose tag the page does not
  have MUST say which. `REQ-VIS-044 integration`
- `iron edit` MUST change one widget by its position, counted from 0, and
  leave every other line of the list as it was: `set widgets.2.tag`,
  `add widgets.0` (in front of the first), `remove widgets.2`, with
  `--file`. A widget written over several lines is changed by its fields.
  `REQ-VIS-041 integration`

A device type's `dashboard:` gives each instance its screen
([device-types.md](device-types.md#a-screen-for-every-instance)). Why the
layout is words and a faceplate is an area:
[ADR 0054](../decisions/0054-a-dashboard-is-a-list-of-widgets.md).

> **Status:** built as above. Gauge, bar, sparkline, tank level, table,
> selector, slider, group, and navigation widgets are not; neither are
> per-widget subscriptions — the page subscribes to every tag of the site.

Normative:

- Display widgets MUST render quality: a `BAD` value is visually distinct,
  never displayed as a plausible number. `REQ-VIS-002 unit`
- Quality MUST be written on a value only when it is not `GOOD`, by one rule
  on every screen: normal is quiet, so that what is abnormal is found at a
  glance (ISA-101), and the absence of a mark means `GOOD`. A missing value is
  never quiet: it reads `UNKNOWN`. This holds in the alarm table, for a
  command's feedback, and for the latest value and the value at the cursor under a trend too. `REQ-VIS-042 integration`
- A tag MUST have one number of decimals wherever its value is shown: 0 for
  an integer without `scaling`; else the fewest that resolve its `deadband`;
  else the fewest that resolve a thousandth of its `range`; at most 6. The
  server derives it ([api.md](api.md#tags)); only `data-iron-format` on a
  mimic overrides it. A reading that would round onto an alarm limit it does
  not have gets more digits, until the two differ. A limit and a value being
  sent are never rounded.
  `REQ-VIS-043 unit`
- Normal state MUST render in neutral greys only — a `GOOD` value, a live
  connection, a trend, an automatic rule, a successful command. Hue is
  reserved for abnormal states: the alarm priorities, and one fault color
  for a quality other than `GOOD`, an unknown value, a suspect clock, a
  lost connection, and a command that failed, was refused, expired, or has
  an unknown outcome. Each of these states MUST also be named in text, so
  none depends on color alone (ISA-101 practice). `REQ-VIS-006 integration`
- A screen that has lost its server MUST NOT pass for a live plant. The page
  is **blind** when its WebSocket closes, when the browser reports itself
  offline, when the machine has slept, or when nothing has arrived for 6 s
  (the server speaks at least every 2 s, `REQ-API-032`), checked every second;
  a restart the server announced (code 1012) gets the same 6 s to come back
  before it counts. The first snapshot after a connection may take 30 s: the
  page stays blind and says that it is loading. While blind, on every screen: a strip says there is no
  live data and gives the time of the last known state; every value that was
  `GOOD` reads `UNCERTAIN`, on cards, tables, faceplates, and mimics alike;
  every panel says `NOT CURRENT` with that time; a trend ends where the data
  ended; a mimic's animation stops; and the absence of alarms is never
  claimed. The page keeps reconnecting by itself, and on return everything
  shown comes from a new snapshot, new history, and a new command list. `REQ-VIS-045 integration`
- While blind the page MUST send no command, manual switch, or
  acknowledgement, and its controls for them are off. A command on its way
  when the link was lost MUST read as outcome unknown, and the page never
  sends it again by itself: only a person's press of Confirm repeats it, under
  the same `request_id` (`REQ-CMD-015`). Asking for another command opens its
  dialog in place of the one that waits, so a Stop is never held back by an
  unknown Start; a request on its way blocks only the same command, for at most
  10 s, and its buttons show it, and it never blocks `false` of a bool command. The unknown command stays named on every
  screen with who sent it and when, through Cancel, a next command, a change of
  screen, and a reload of the tab, with the note that Cancel does not recall
  it, until the journal knows that `request_id` or a person dismisses it; then
  the journal's result is the only one shown. Only the journal's record, or a
  refusal that says nothing was sent, ends the unknown. The strip sends a person who must stop something now to the stop
  at the equipment. `REQ-VIS-046 integration`
- A command or a switch of automatic control that the server refused MUST stay
  explained on the screen, in an operator's words, until the next attempt at the same command or switch. When
  a command is refused as late twice in a row, the page says that the
  connection is too slow for commands and points to the stop at the equipment. `REQ-VIS-047 integration`
- The command journal and every command dialog MUST show a reason as its
  sentence (`REQ-CMD-036`), never as a bare code, and in the same words in both; a refusal
  answered on the spot may say more, such as the limits or the seconds left. The
  journal keeps the code and the text stored with it in the row's details. `REQ-VIS-049 integration`
- A value outside a command's `limits` MUST be refused at the field, naming the
  limits, before a confirmation is offered; the Command Service still checks
  every request (`REQ-CMD-013`). `REQ-VIS-050 integration`
- The label of a control that asks before it acts ends in `…`, on a dashboard,
  in the command panel, and on a mimic alike; a control whose press acts at once
  has none. On a mimic the page MUST add the `…` to the last plain text of a
  command element that lacks it; the file is not changed, and the editor shows
  the author's text. `REQ-VIS-051 integration`
- Every time MUST be shown on a 24-hour clock whatever the browser's language,
  and with its date when that is not today. `REQ-VIS-052 integration`
- An `UNCERTAIN` value of a tag the server marks `simulated`
  ([api.md](api.md#tags)) MUST read `UNCERTAIN · SIMULATED` on cards, tables,
  faceplates, and dialogs; a mimic, whose author left room for one word, writes
  `SIMULATED` where it would write `UNCERTAIN`. A value that is only not current
  reads `UNCERTAIN` alone. `REQ-VIS-053 integration`
- When the server says that the site is a simulation
  ([api.md](api.md#tags)), the top bar MUST say `SIMULATION` on every screen,
  on desktop and tablet, with no way to dismiss it, and say on hover and to a
  screen reader that the values are invented and commands reach no equipment. `REQ-VIS-054 integration`
- The alarm list MUST show each alarm's priority as text (`P1`–`P4`) in a
  color of its own, distinct for each of the four priorities and from the
  fault color; an unacknowledged alarm's priority mark MUST be filled and
  an acknowledged one outlined. `REQ-VIS-007 integration`
- Control widgets MUST reference a command definition; binding a control
  widget to a tag, or a button to a value the command would refuse, is a
  validation error (IRON-E162). `REQ-VIS-003 unit`
- The WebSocket is read-only. A control widget does not send anything on it:
  it submits a command request to the Command Service endpoint, and renders
  the command's lifecycle as it comes back
  ([read-write-separation.md](read-write-separation.md),
  [command-path.md](command-path.md)).
- A widget is a Svelte 5 component against one contract: it declares the
  tags (display) or command (control) it binds, and receives
  `{value, quality, timestamp}` as reactive state. Custom widgets implement
  the same contract; `iron validate` rejects a widget that binds a control to
  a tag or a display to a command. **In v1 custom widgets reach users by
  being contributed to the built-in library** — the UI is embedded in the
  binary, and a runtime loading mechanism for widgets is *deferred* with its
  trigger in [business/deferred.md](../business/deferred.md). SVG mimics
  cover the "my own picture" need without any code.
- A widget MUST NOT compute plant-meaningful values. If a number deserves
  display, it deserves to be a tag — with quality, history, and alarms — and
  derived tags are the mechanism: one `derived:` expression in a tag file
  ([tag-model.md](tag-model.md)). Widgets
  own pixels and session state (selection, sort order, trend zoom), nothing
  else. This is fat-model/skinny-view for the plant floor: a value computed
  inside a screen exists only on that screen, and two screens will one day
  compute it differently. `REQ-VIS-004 unit untested`

Trend charts are the one non-Svelte runtime dependency (uPlot, 45KB, zero
deps), fed by the historian's rollups with LOCF semantics
([historian.md](historian.md)).

## Layer 2 — SVG mimics

Any SVG element binds to a tag with `data-iron-*` attributes. A mimic is the
optional file `config/mimics/<name>.svg`; the name, a lowercase path segment,
is the screen's address. No project needs one
([cli.md](cli.md)).

```svg
<text data-iron-tag="reactor_01.temperature" data-iron-format="%.1f °C">--.-</text>

<circle data-iron-tag="pump_01.running"
        data-iron-class-true="state-on"
        data-iron-class-false="state-off" cx="150" cy="300" r="25"
        stroke="currentColor"/>

<rect data-iron-tag="tank_01.level"
      data-iron-fill="vertical" data-iron-range="[0, 100]"
      x="500" y="100" width="100" height="300"/>

<g data-iron-command="pump_01.start_cmd" data-iron-command-value="true">
  <rect width="90" height="40" fill="#f3f4f6" stroke="currentColor"/>
  <text x="45" y="25" text-anchor="middle" fill="#111827">START</text>
</g>
```

### Binding contract

| Attribute | Value | Effect |
|---|---|---|
| `data-iron-tag` | a tag path | binds the element to the tag |
| `data-iron-format` | printf text with exactly one `%d`, `%f`, or `%s` (flags, width, `.precision`; `%%` is a percent sign) | the text of a `text` or `tspan`; without it a number has its tag's decimals (`REQ-VIS-043`) |
| `data-iron-class-true` / `-false` | class names | added while a bool tag has that value |
| `data-iron-animate-true` / `-false` | `spin`, `pulse`, or `flow` | the animation runs while a bool tag has that value |
| `data-iron-fill` + `data-iron-range` | `vertical` or `horizontal`, and `[min, max]` | a `rect` with numeric `x`, `y`, `width`, `height` is sized by a numeric tag: vertical grows from the bottom, horizontal from the left |
| `data-iron-color-map` | two or more `value:#rrggbb` stops, values ascending | the fill, interpolated linearly between stops and clamped outside them |
| `data-iron-visible-true` / `-false` | empty or `true` | the element is shown only while a bool tag has that value |
| `data-iron-quality` | a tag path | the element shows that tag's quality: a `text` names it unless it is `GOOD`, or `SIMULATED` beside a value text of that tag |
| `data-iron-command` + `data-iron-command-value` | a command path; a number or `true`/`false` | a click asks for confirmation, then sends the value |

Mechanics: one `Mimic` Svelte component parses the SVG once, indexes the
bound elements by tag, and, once per animation frame, patches the bound
elements whose own tag changed, writing only the values that differ. Re-rendering the whole SVG per update is rejected by design: 200
bound elements at 10Hz would mean 2,000 full re-renders/sec; a bound
element updates three attributes. Classes resolve against the UI's
stylesheet, which ships `state-on` and `state-off`, the default for a
normal two-state element (a running or a stopped pump: filled and hollow,
so the element carries an outline), and the hue classes `fill-red-500`,
`fill-amber-500`, and `fill-green-500` for abnormal states
([REQ-VIS-006](#layer-1--widget-dashboards)), with `fill-gray-400` kept for
existing drawings; a class it does not define has no effect.

Normative:

- A mimic MUST be well-formed XML of at most 1 MiB, with elements nested at
  most 64 deep (`IRON-E116`), whose root is `svg`, and
  MUST draw only from the allowlist: the elements `svg g defs title desc
  rect circle ellipse line polyline polygon path text tspan linearGradient
  radialGradient stop clipPath use`; geometry and presentation attributes,
  `id`, `class`, `data-iron-*`, and the declarations of the SVG namespace
  (`xmlns`, `xmlns:svg`) and of XLink (`xmlns:xlink`); `xml:space` of
  `default` or `preserve`; a `style` of presentation properties,
  `line-height`, `font-style`, `font-variant`, `font-stretch`, and
  `-inkscape-font-specification` whose
  values call no function but `rgb`, `rgba`, `hsl`, and `hsla`; and `href`
  only on `use` and only to `#id`, `url()` only to `#id`. A script, a
  `foreignObject`, an event handler, a `style` element, a DOCTYPE, a
  processing instruction, an undefined entity, or anything else outside the
  allowlist MUST be a validation error (`IRON-E110`, `IRON-E111`): a mimic
  is untrusted markup and nothing is dropped silently. Comments and the XML
  declaration are not content and are not reported. `REQ-VIS-008 unit`
- The `svg` root MUST declare the SVG namespace as its default namespace
  (`xmlns`), and an `id` MUST be carried by one element only (`IRON-E117`,
  `IRON-E118`): a browser draws nothing outside the namespace, and an `id`
  names exactly one element for a `url(#…)`, a `use`, and the editor. `REQ-VIS-028 unit`
  The root is therefore an unprefixed `svg` carrying the default `xmlns`: a
  prefixed root such as `<svg:svg xmlns:svg="…">`, which Inkscape can
  emit, is outside the allowlist (`IRON-E111`), and its hint says to save
  as Plain SVG, in the default namespace.
- `iron server` MUST serve only the sanitized form of a mimic that
  validated, and MUST NOT start with one that did not, so no script, event
  handler, or external reference reaches a browser. `REQ-VIS-009 integration`
- An attribute of the table above MUST carry a value of its form, an
  attribute `data-iron-*` outside the table is an error, and an attribute
  that needs a companion (`format` on a `text`, `fill` with `range` on a
  `rect`, a tag for every attribute but `tag`, `quality`, and `command`; a
  `command-value` for every `command`) MUST have it (`IRON-E112`,
  `IRON-E113`). `REQ-VIS-010 unit`
- Every tag a mimic names MUST exist, and its type MUST fit: `class`,
  `animate`, and `visible` read a bool tag; `fill` and `color-map` read a
  numeric one (`IRON-E114`). `REQ-VIS-011 unit`
- Every command a mimic names MUST exist, and its `command-value` MUST be
  of the command's type and inside its `limits` (`IRON-E115`).
  `REQ-VIS-012 unit`
- A bound element whose tag is `BAD` or has no value MUST show that in text
  (`BAD`, `NO VALUE`) and be drawn as a fault — its fill, class, and
  animation reset, a dashed stroke in the fault colour, its inner detail
  left readable; an `UNCERTAIN` value MUST be shown with its quality named
  beside it (`SIMULATED` for an invented one, `REQ-VIS-053`) — never a plausible stale number.
  A quality text always says `BAD`, `UNCERTAIN`, or `NO VALUE`; it stays empty only for `SIMULATED` when the same
  mimic has a value text of that tag, which says it already. `REQ-VIS-013 integration`
- Where the UI draws a mimic, the paint the mimic leaves unset MUST follow
  the theme: the drawing inherits the UI's text colour as its default
  `fill` and as `currentColor`, so an unpainted text or shape, and a
  `stroke="currentColor"`, is drawn in it in light and dark, while a `fill`
  or `stroke` the author set on the element or on an ancestor MUST be drawn
  unchanged. The page behind the drawing is the shell's surface colour. The
  theme's colour is not readable on every fixed colour, so a shape painted
  a fixed colour carries content painted to match, as the examples' buttons
  do. `REQ-VIS-029 integration`
- Each class the stylesheet ships for mimics MUST resolve through a token
  with a value per theme: `state-on` and every hue class at least 3:1
  against both page colours (`--surface`, `--bg`) of its theme, `state-off`
  at least 3:1 from `state-on`, and the theme's ink at least 3:1 on both
  state fills, so a mark drawn in `currentColor` on a two-state element
  reads in either state. `REQ-VIS-030 integration`
- A mimic MUST NOT write. A click on a command element MUST open a
  confirmation naming the command and the value, MUST send nothing until it
  is confirmed, and then MUST submit the request to the Command Service
  ([api.md](api.md#commands)) and show its lifecycle. `REQ-VIS-014 integration`

Workflow: draw in Inkscape/Figma (or generate with AI), export plain SVG,
add bindings by hand or in the [visual editor](#layer-3--visual-editor) of
`iron dev`, `iron validate` confirms every referenced tag and command
exists, commit the SVG to Git. `iron dev` reloads a saved mimic.

> **Status:** built. `config/mimics/*.svg` is validated, served by
> [api.md](api.md#mimics), and drawn live by the `Mimic` component;
> `examples/pump_station` carries a sample (tank, pump, pipe, two values, a
> run and a stop button), readable in both themes: unpainted text and
> `currentColor` follow the theme (`REQ-VIS-029`). [The standard symbol
> library](#the-standard-symbol-library) is built as files, a manifest, and
> a placing function; no screen offers it yet — the editor's palette will.
> Not built: the
> screen subscribing to only its own tags — the page holds one socket for
> every tag and the `Mimic` reads its own from it. `iron explain` does not
> list mimics yet. The UI's entry point is the Mimics screen of the shell, a tab per
> mimic (`#/mimics/<name>`). Inkscape 1.4's plain SVG validates for shapes,
> groups, and text, its chosen fonts included; the `sodipodi:` and
> `inkscape:` metadata Plain SVG removes stays refused.

### The standard symbol library

IRON ships its own process symbols, in the style of ISA-5.1 symbols and
high-performance HMI graphics (ISA-101); IRON has not been assessed
against either standard. They were drawn from scratch for IRON and are
Apache-2.0 like the rest of the repository; none is traced or copied from
a vendor's library or from FUXA. All of them, in each state and in both
themes: [symbols.png](../assets/symbols.png),
[symbols-dark.png](../assets/symbols-dark.png); a pump station drawn
only from them: [symbols-demo.png](../assets/screenshots/symbols-demo.png).

- **Files.** One symbol is one file `ui/src/lib/symbols/<category>/<id>.svg`
  holding a single `<g id="<id>">` made only of the allowlist above; the
  typed manifest `ui/src/lib/symbols/manifest.ts` lists each symbol's
  category, name, search keywords, size, ports, slots, and editable texts.
  The UI build embeds the files as text (`library.ts`); a Rust test reads
  them from disk.
- **The grid.** A symbol's cell is a whole number of 10-unit modules —
  60 × 60 for most equipment, more for vessels and conveyors — and its
  default size is that cell, one unit to one page unit. Outlines are 2
  units of `currentColor`, details 1.5, pipes 4 units of the ink at 50 %
  opacity with square ends; joins and caps are round. Fills are none or a
  state class; no gradient, shadow, or depth, and no hue in a normal
  state: only the alarm marks carry the shell's priority tones and shapes.
  Ports lie on the cell's edge on the 10-unit grid, so a pipe placed on
  the page grid meets a symbol without a gap or an overlap. A symbol scaled
  away from its default size scales its strokes too, and its text is
  legible from the default size up, not at thumbnail size. A symbol with
  no state part looks the same in every state.
- **Placing copies.** A placed symbol is ordinary SVG copied into the
  mimic: one `<g>` with a `transform`, its ids renamed under the
  instance's prefix (`REQ-VIS-028`; placing refuses a prefix whose ids,
  internal ones included, are already in the mimic), its bindings written
  as plain `data-iron-*` attributes, a command slot's value always
  supplied by the placer. In a symbol turned by a quarter turn, each text
  is turned back about its own anchor so it still reads left to right.
  It is not an instance: a later change to the
  library does not reach a mimic that holds a copy. Instances that stay
  linked arrive with device types in the editor's P2
  ([editor.md](../vision/editor.md#the-mvp-and-the-phases)).
- **Slots.** A slot names the parts of a symbol an engineer binds, by id
  suffix, the kind of tag it reads (bool, numeric, or a command), and the
  attributes a default placement writes. The conventions: `body` takes
  `state-on` and `state-off` (running, open, closed, firing); `fault` is
  shown with `fill-red-500` while its bool is true, and is left out when
  unbound; `level` is a vertical fill of `[0, 100]`; `value` is a text with
  a format; an alarm's `mark` is shown while its bool is true; `command`
  sends a value. What a symbol offers lives in the manifest, never as
  `data-iron-*` in the file (`REQ-VIS-010`).
- **Recognising an instance.** The editor reads an instance from the file
  alone, with no extra attribute: a `<g>` whose id is the symbol's id with
  `-` written `_`, then `_` and a number (`pump_centrifugal_1`) is an
  instance of that symbol, and a slot's part is the descendant whose id is
  the instance's id, `-`, and the part's name from the manifest (a copy
  made by Duplicate keeps the pattern, a trailing `-2` allowed). A slot is
  offered when all its parts are present, or when it is optional and none
  is (binding it then adds the part). An instance edited so that a part is
  gone, or renamed away from the pattern, simply offers fewer slots or none.
  Choosing a tag writes the slot's attributes in one dry-run request.
- Every symbol of the library MUST validate as a mimic on its own and when
  placed with every slot bound against the pump station example's tags, and
  the manifest MUST list exactly the library's files with every part and
  text it names present in its file. `REQ-VIS-032 unit`

Drawn simpler than paper practice, to stay inside the allowlist: the
filter's medium is a dashed line, not a mesh `pattern`; the screw feeder's
flights are straight strokes, not a helix; texts are horizontal, never on
a path. The flow animation's dashes stretch with a straight pipe that is
scaled to a length; the pipe router of P3 draws runs as single paths.

## Layer 3 — Visual editor

Inkscape or an AI still draws well; what is slow is binding a drawing to
tags and keeping it right. The visual editor is a route of the shell,
served only by `iron dev`. The mimic file is the document and the only
truth: the editor draws it with the `Mimic` component the operator screen
uses, fed by the simulator, and keeps selection handles, guides, and the
grid in an overlay that is never saved. Each completed gesture becomes one
request of [edit operations](config-lifecycle.md#edit-operations) on the
file text. The choices and the alternatives:
[ADR 0044](../decisions/0044-a-web-editor-of-edit-operations.md); the
phases, the first scope, and the prototype that confirms it:
[vision/editor.md](../vision/editor.md). Only the first two phases are
specified here; device-type objects, then symbols and pipes, are written
with the phase that builds them.

- The editor MUST be served only by `iron dev`, which always runs the
  simulator ([cli.md](cli.md#iron-dev)), MUST draw a mimic with the
  `Mimic` component and live simulated values, and MUST change the project
  only through edit operations ([api.md](api.md#the-iron-dev-editor)),
  never by uploading a document the browser built. `REQ-VIS-022 integration`
- A completed gesture MUST produce exactly one writing edit request — a dry
  run writes nothing and is not counted — and the working-tree diff it
  makes MUST touch only the lines of the element it names, the lines of its
  opening tag included. `REQ-VIS-023 integration`
- A refused edit or a dry run that does not validate MUST NOT write, and
  its diagnostic MUST be shown at the element it concerns. `REQ-VIS-024 integration`
- In edit mode a click on a command element MUST select it and send
  nothing. `REQ-VIS-025 integration`
- Every action of the first phase MUST have a key path, proven by the
  Playwright suite. A pointer placement has this keyboard equivalent: Enter
  (or the insert button) places a default-size shape, tag element, or command
  button at the centre of the view, and the geometry fields and the arrow keys
  then position and size it; a symbol tile of the palette is placed by Enter or a double-click at the same centre; a marquee has this one: Shift+arrow in the element
  tree extends the selection one element at a time, and Ctrl+A selects all.
  `REQ-VIS-026 integration`
- The editor's own chrome MUST use neutral greys, with hue only for
  diagnostics and one accent colour for interactive emphasis (a primary
  action, the selected tab or row, the focus ring, links); the alarm
  priority and fault hues stay reserved for their meanings, and the accent
  appears on no operator screen — a screen that shows plant state; the login
  form shows none and is not one. `REQ-VIS-027 integration`
- Every value the editor writes (a snap result, a guide alignment, align,
  distribute, a geometry field, a drop or paste position) and every number
  it shows in a geometry field or readout MUST be computed from the file's
  attributes alone, through one source box per element: a shape's geometry
  attributes, a text's anchor, `text-anchor`, `font-size`, and a fixed
  per-character width estimate, a group's children under its transform, and a
  path's coordinates when they are straight segments, otherwise the operation
  is refused with the reason. A box measured in the browser MUST NOT reach
  the file, so the same gestures write the same bytes on any machine, with
  any installed font. `REQ-VIS-031 unit`

> **Status:** the Phase 0 prototype is built: the route `#/edit/<name>`,
> opened from the Mimics screen under `iron dev`, with a header, a canvas
> toolbar, a left panel whose tabs hold the element tree and the tag browser
> with live values, the page drawn by `Mimic`, the overlay, the inspector
> with its tag picker (the page's own properties when nothing is selected),
> and a diagnostics panel under a status bar, in light and dark, built on
> the kit of [the design system](../vision/editor-ux.md#the-design-system). It selects, binds `data-iron-tag` (by drop, picker, or key, each
> dry-run first), undoes and redoes, and toggles Edit and Run, for the
> engineer role under `iron dev`. P1's canvas part is built on it:
> selection by click, Shift/Ctrl-click, marquee, the tree, and group levels;
> move, nudge, resize by handle or key, align and distribute of a
> multi-selection, each one request; delete, duplicate, copy and paste
> within and between mimics, z-order, group and ungroup, written as `add`
> and `remove` of the elements' own bytes; a grid with snapping and smart
> guides; zoom and pan; session-only hide and lock; naming by F2; numeric
> geometry fields; a context menu. P1's bindings part is built on that:
> the inspector's binding table writes every attribute of the
> [binding contract](#binding-contract) — the tag, a text's format with a
> builder, the bool rows of class, animate, and visible with the row the
> live value selects marked, a rect's fill and range, a colour map's stops,
> quality, and a command and its value — for one element or a
> multi-selection, each change dry-run and then one request; a tag dropped on
> empty page, or Enter on a tag with nothing selected, places a finished,
> bound element, and a command dropped there its button; a small insert set
> (text, rectangle, ellipse, line) and paint fields, brought forward from
> the drawing phase; a new mimic ([REQ-CFG-019](config-lifecycle.md#edit-operations-on-a-mimic));
> and a changes view of this session. Its keys and their checks:
> [editor-ux.md](../vision/editor-ux.md#the-shortcut-map); its measurement:
> [editor.md](../vision/editor.md#phase-0--the-prototype). Not built: the
> changes view against Git HEAD (the session's diff is built) and the tag
> table. The symbol library is placed from the Objects tab (search, drag or
> Enter, slots bound from the inspector, Size presets); not built: pipes that
> route themselves, quarter-turn rotation of an instance, and instances of
> device types.

## Trade-offs accepted

- **SVG, not Canvas/WebGL.** SVG degrades above ~5,000 DOM elements. Operator
  screens run 100–500 elements; a whole-refinery view should be split into
  linked screens anyway. Canvas would sacrifice accessibility and free
  browser hit-testing for a scale IRON does not target.
- **No collaborative editing.** Mimic design is single-user in practice; Git
  handles merges, and a stale edit is refused
  ([api.md](api.md#the-iron-dev-editor)); a simultaneous-editing tool is
  parked in [deferred.md](../business/deferred.md).
- **uPlot for trends.** The one non-Svelte runtime dependency; writing a
  high-frequency time-series chart in Svelte would be worse on every axis.
- **No import of proprietary symbol formats.** SVG is the universal vector
  format; converters can be community tools.

## Open questions

- ISA-5.1 symbol style vs. modern flat style designed for screens?
- Mobile: auto-simplified mimic views, or separate Layer 1 dashboards for
  phones? (Layer 1 adapts naturally; free-form SVG does not.)
- Offline viewing via service worker — useful for poor connectivity, adds
  complexity. The edge agent's local fallback page
  ([edge-agent.md](edge-agent.md)) covers the most critical case already.
