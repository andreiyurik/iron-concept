---
status: proposed
type: decision
---

# ADR 0043 — SVG mimics are validated, not cleaned

## Context

A mimic is an SVG a person or an AI drew, and a browser runs whatever an SVG
carries: a `<script>`, an `onload`, a `foreignObject`, an external `href`
or `url()`. The operator's page also holds the session that sends commands
([security.md](../specs/security.md)). The format is
[visual-system.md](../specs/visual-system.md#layer-2--svg-mimics).

## Decision

- **Reject, do not strip.** The validator reports everything outside an
  allowlist as an error with a file position and a hint; the server starts
  only with mimics that validated, and serves the sanitized text the
  same read produced, so a dropped element is never a surprise on a screen. A cleaner that silently removed a valve's handler would leave a
  picture that looks right and does not work.
- **An allowlist, not a denylist.** Elements, attributes, and `style`
  properties are listed; `url()` and `href` may only point at `#id`.
  New browser features are refused until someone adds them.
- **One reader.** `iron-config::mimic::read` parses with `quick-xml`
  (already in the tree through `calamine`, no new license), reports, and
  writes the served text in one pass, so what is validated is what is served.
- **The UI parses the served text with `DOMParser` and never `innerHTML`.**
- **Mimics are part of the configuration hash**, so `iron dev` reloads a
  saved mimic and nothing else changes it.
- **Classes name the UI's stylesheet.** A mimic cannot carry a `<style>`;
  `class-true` and `animate-true` name classes and three animations the UI
  ships.

## Alternatives

- **Sanitize silently (DOMPurify-style)** — hides mistakes and trusts the
  cleaner to be complete.
- **Serve as a sandboxed `<img>` or `<iframe>`** — no script can run, but
  no binding can reach the elements either.
- **The Content-Security-Policy alone** — it is already set and blocks inline
  script, but a proxy that rewrites headers removes it; the allowlist does
  not depend on a header.
- **Hand-written XML reader** — a parser to own for a hostile input.

## Consequences

- An Inkscape file with `sodipodi:` and `inkscape:` metadata is refused
  until saved as Plain SVG; the hint says so.
- Plain SVG text carries `xml:space` and, in `style`, `line-height`,
  `font-style`, `font-variant`, `font-stretch`, and Inkscape's
  `-inkscape-font-specification`; all are inert — no script, no reference,
  and their values pass the same no-function filter — so `xml:space`
  (`default` or `preserve` only) and those properties joined the allowlist,
  and a refused `style` property is named without sending the user back to
  Plain SVG, which keeps it. Namespaced `sodipodi:` and `inkscape:`
  attributes stay refused.
- A browser quirk the allowlist did not foresee is a bug in the allowlist,
  and `style` is the widest door: its properties are listed and its values
  may not call functions other than the colors.
- No symbol library yet; `class` names that the stylesheet does not define
  do nothing.

## Revisit when

- Integrators draw mimics in tools whose plain export still carries metadata
  the allowlist refuses (add the attribute, or a `--strip` that prints
  what it removed).
- A mimic needs images or fonts: serve them from the project, never by URL.
