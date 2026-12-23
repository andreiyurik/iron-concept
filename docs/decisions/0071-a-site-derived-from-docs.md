---
status: proposed
type: decision
---

# ADR 0071 — The site is derived from docs/, with Astro and Starlight

## Context

The guides, the specs, and these records are Markdown in `docs/`, written to be
read on GitHub. A person who is not a developer needs a first page, a menu, and
a search. A second copy of the text would soon disagree with the first.

## Decision

1. **`docs/` stays the only source.** `site/scripts/pages.mjs` derives a page
   from each file: the first heading becomes the title, the first sentences the
   description, and a link to a file becomes a link to its page, or to GitHub
   when the file has none. The derived pages are not committed.
2. **Astro with Starlight** builds plain HTML: menu, search that runs in the
   browser, light and dark. Both are MIT. Versions are exact.
3. **One page is written for the site:** the first one. It claims nothing that
   the README does not.
4. **A dead link fails CI,** a link to a section included
   (`site/scripts/links.mjs`, `REQ-OPS-026`).
5. **`llms.txt`** lists the pages with their descriptions, for an agent.

## Alternatives

- **MkDocs Material, Docusaurus, VitePress.** Each would do. Starlight brings
  search, themes, and more languages without a plugin, and Node 22 is already
  needed to build the UI.
- **Pages written in the site's own folder.** The text would leave the
  repository's checks and GitHub's view, or exist twice.
- **GitHub alone.** No menu, no first page for someone who does not know what a
  repository is.

## Trade-offs

- `site/` adds more than 350 npm packages to what is downloaded for a site build.
  None of them reaches the `iron` program.
- A guide cannot use Starlight's own components: the same file must read well on
  GitHub.

## Revisit when

- A page needs something plain Markdown cannot show.
- The documentation of more than one released version has to stay online.
