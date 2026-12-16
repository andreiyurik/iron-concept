# Third-party material in the UI

## Icons: siemens/ix-icons 4.0.1 (MIT)

The 22 icons in `src/lib/kit/icons.ts` are the path data of the same-named
files in the `svg/` folder of `@siemens/ix-icons` 4.0.1
(https://github.com/siemens/ix-icons), with the export wrapper, ids, and
`fill`/`stroke="none"` attributes removed so that `currentColor` paints them:
`close`, `check`, `chevron-down`, `chevron-right`, `chevron-up`, `add`,
`minus`, `search`, `more-menu`, `info-filled`, `warning-filled`,
`error-filled`, `success-filled`, `undo`, `redo`, `copy`, `pen`, `eye`,
`lock`, `zoom-in`, `zoom-out`, `circle-dot`.

## Visual values: siemens/ix 6.1.0, community theme (MIT)

The neutral steps used for control borders and disabled text in
`src/app.css` (`#5b6a71`, `#919ca1`), the 4 px spacing grid, the 24, 32 and
40 px control heights, the 2 and 4 px radii, the 12 and 14 px type sizes with
weights 400, 600 and 700, and the shadow of a raised surface are read from
the published `@siemens/ix` 6.1.0 theme (`scss/theme/community`). No iX
component code, logo, name, brand theme, or font is used.

```
MIT License

Copyright (c) 2018 (@siemens/ix) and 2022 Siemens AG (@siemens/ix-icons)

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Accent: IBM Carbon (Apache-2.0)

The accent hues in `src/app.css` (`--blue-10` to `--blue-80`) are values of
the published `@carbon/colors` 11.64.0 and `@carbon/themes` 11.88.0
(https://github.com/carbon-design-system/carbon, Apache-2.0): Blue 60
`#0f62fe`, its hover `#0050e6`, Blue 70 `#0043ce`, Blue 80 `#002d9c`, and
Blue 50, 40, and 30 for the dark theme. Colour values only; no Carbon code
or asset is used.
