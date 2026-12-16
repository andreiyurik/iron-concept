---
status: proposed
type: decision
---

# ADR 0047 — Own Svelte components on iX's open visual language, with a Carbon accent

## Context

The shell and the editor were styled from a handful of hand-picked tokens.
An automation engineer judges a product by whether it looks like the
industrial software they already trust, and the editor needs controls the
shell never had: a property grid, menus, tabs, number fields, tooltips. The
look must stay professional without inventing a style, must keep
[REQ-VIS-006](../specs/visual-system.md#layer-1--widget-dashboards)'s rule
that hue on an operator screen means "abnormal", and must not touch the
mimic colours fixed by REQ-VIS-013, 029 and 030.

## Decision

1. **The visual language is the Siemens Industrial Experience (iX)
   community theme**, read from the published `@siemens/ix` 6.1.0 (MIT): the
   4 px grid, control heights 24, 32 and 40 px, radii 2 and 4 px, a 12 and
   14 px type scale with weights 400, 600 and 700, border, hover, pressed,
   focus and disabled anatomy, and a shadow only for raised surfaces.
2. **The components are our own Svelte 5 components** in `ui/src/lib/kit/`
   on `app.css` tokens: reference ramps, then semantic tokens (surfaces,
   borders, text, accent and its states, focus, disabled, raised shadow).
   Individual icons from `@siemens/ix-icons` (MIT) are inlined; nothing from
   iX is a dependency.
3. **The accent is IBM Carbon's interactive blue**, not iX's turquoise:
   Blue 60 `#0f62fe` on light, Blue 50 `#4589ff` on dark, with Carbon's hover
   and active steps; text and icons-as-text use a separate `--accent-text`
   (Blue 70 `#0043ce` on light, Blue 40 `#78a9ff` on dark) because the fill
   blue is below 4.5:1 as text on some surfaces. It marks interactive emphasis in engineering chrome and
   neutral forms only, through the `data-chrome="engineering"` scope; outside
   it the accent tokens are the grey text colour, so a kit component placed
   on an operator screen stays grey ([REQ-VIS-027](../specs/visual-system.md#layer-3--visual-editor)).
4. **The font stacks are unchanged.** No Siemens Sans, logo, name, or brand
   theme is used. Values and icons are recorded in `ui/THIRD-PARTY.md`.
5. **A gallery at `#/kit` under `iron dev`** shows every component in every
   state and size on two surface levels; it is the review surface and is
   screenshotted in both themes.

## Alternatives

- **iX's web components:** a Stencil runtime and lazily loaded chunks in an
  embedded single binary, Svelte 5 integration undocumented, and no editor
  components (property grid, tree, canvas chrome).
- **Inventing a style:** costs the familiarity that is the point, and each
  control would be a fresh design decision.
- **Carbon or Fluent wholesale:** their components are React-first, and
  either would replace the shell's neutral operator look with a brand.
- **iX's turquoise accent:** rejected by the owner in favour of Carbon's
  blue, which reads as neutral interactive blue rather than a brand hue.

## Trade-offs

- We track iX's look by hand. iX ships a breaking major about twice a year;
  that does not bind us, because we read values and copy none of its code.
- The primary button's fill is Blue 60 `#0f62fe` in both themes. Its text
  (white) meets 5.0:1, but on the dark surfaces the fill alone measures 3.59
  on `--bg`, 3.24 on `--surface` and 2.78 on `--surface-2` and
  `--surface-raised`, below the 3:1 non-text floor on the last two. A 1 px
  Blue 50 `#4589ff` border carries the boundary at 4.15 or more on every dark
  surface; the kit test asserts the border and records the fill figures
  with their floor. On light the fill measures 3.33 to 5.00.
- Two ramps of greys coexist: the operator greys that REQ-VIS-006 and the
  mimic contrast tests fix, and iX's steps for borders and disabled text.
- A kit that is grey by default and blue by scope needs the scope applied
  deliberately; a forgotten attribute degrades to the safe look.

## Revisit when

- iX publishes a licence change for tokens or icons, or Carbon changes its
  interactive blue.
- Engineers ask for a density the 24, 32 and 40 px steps do not cover.
- The operator screens adopt the kit and the grey-only rule is reconsidered.
