# Mimics (`config/mimics/*.svg`, optional)

A process picture the operator sees live. Draw plain SVG, then bind elements
with `data-iron-*` attributes; `iron validate` checks every tag and command.

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100">
  <text data-iron-tag="station.tank_level" data-iron-format="%.0f %%" x="10" y="20">--</text>
  <circle data-iron-tag="pump_1.running" data-iron-class-true="state-on"
          data-iron-class-false="state-off" cx="60" cy="60" r="20" stroke="currentColor"/>
  <g data-iron-command="pump_1.run" data-iron-command-value="true">
    <rect x="100" y="40" width="60" height="30" fill="#f3f4f6" stroke="currentColor"/>
    <text x="130" y="60" text-anchor="middle" fill="#111827">RUN</text>
  </g>
</svg>
```

Unpainted text and shapes, and `currentColor`, take the screen's text colour
in the light and the dark theme; a shape painted a fixed colour needs its
text painted too, as the button above. A normal two-state element uses
`state-on` and `state-off` (filled and hollow, so give it an outline); the
hue classes `fill-red-500`, `fill-amber-500` and `fill-green-500` are for
abnormal states, and `fill-gray-400` stays for existing drawings.

Scripts, event handlers, external references, and editor metadata are errors
(IRON-E110, IRON-E111): export plain SVG. A button only asks; the operator
confirms and the Command Service writes. The attributes are listed in
docs/specs/visual-system.md of the IRON repository, or in the IRON-E112 hint.
