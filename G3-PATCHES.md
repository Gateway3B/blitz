# G3 patches

This fork's `g3` branch is upstream `DioxusLabs/blitz` `main` plus the commits
below, oldest first. `main` here mirrors upstream untouched. Each upstream PR is
one squashed commit titled `g3: <what> (DioxusLabs/blitz#NNNN)`; our own work
uses the same `g3:` prefix without a PR number. Review this file on every
rebase. The plan these serve is in [G3-ROADMAP.md](G3-ROADMAP.md).

Base: upstream `main` at `56fe76f18` (2026-12-04).

## Tooling (not for upstream)

| Commit | What |
| --- | --- |
| `g3: roadmap, patch list and CSS feature probes` | `G3-ROADMAP.md`, this file, `g3/probes` (pages whose swatches turn green per working CSS feature), `g3/tools/probe-report.mjs` (reads a screenshot of one), `g3/tools/local-patch-check.mjs` |
| `g3: page-by-page parity harness against Chrome`, `g3: compare element boxes with Chrome in the parity harness`, `g3: render inline SVG natively in g3_render` | `examples/g3_render.rs` renders HTML files to PNGs of exactly the viewport and dumps every element's border box; `g3/tools/parity.mjs` does the same in headless Chrome, scores each page pair and lists the innermost elements whose size differs. How we find engine bugs: see "Parity" in the roadmap. |

## Carried upstream PRs

Oldest first. "Reworked" means the idea was re-applied to current code rather
than the patch.

| PR | What | Why we carry it | Upstream | Conflict notes |
| --- | --- | --- | --- | --- |
| #1826 | `:has()` with invalidation, plus our follow-up `g3: invalidate :has() for :empty and child-index changes of other children` | About 170 `:has()` selectors across the g3 code (133 in g3-ui's stylesheet). Stylo parsed it but it was off | open | Applied cleanly. The follow-up is ours and should go upstream with it. |
| #800 | `:nth-child(An+B of S)` with sibling invalidation | Selectors 4 completeness; it failed our CSS feature probe. No uses in g3-ui today | open | Reworked into `stylo/nth_of.rs` on the current mutator. |
| #1015 (continues #893) | `text-overflow` (ellipsis or string, inline-end side, LTR and RTL) | 37 uses | open | Reworked onto the current inline layout and painter. |
| #1541, #1542, #1546, #1548, #1551, #1552, #1555, #1554, #1553 | Native inline SVG (`svg-native` feature, `DocumentConfig::native_svg`): shapes laid out and painted from the live DOM so CSS `fill`, `stroke`, custom properties, transitions and animations apply; gradients, text, clip paths, masks, images, hit testing | About 400 CSS-styled SVG uses (every icon in g3-ui, g3-charts, the Swift Circuits board chrome). With usvg an inline SVG is a static image that CSS cannot reach. | all open | Two small conflicts with our own work: the `resolve()` container-query loop (the SVG layout pass now runs inside it) and the `node` re-exports. `g3: tests and probes for CSS-styled native SVG` is ours. |

## Our own engine work

| Commit | What | Why | Upstream plan |
| --- | --- | --- | --- |
| `g3: container size queries` | `@container` size queries, named containers, the `container` shorthand and `cq*` units. `resolve()` now alternates style and layout until every size container's content box matches the size its descendants were styled against (`packages/blitz-dom/src/container_queries.rs`). Needs the Stylo patch below. | g3-ui's app shell, pages and headers are query containers (82 `@container` rules across the g3 apps); nothing existed upstream. | One PR to Blitz once the Stylo change is released. Not done: size containment of the container's own intrinsic size (needs Taffy support), `container-type: scroll-state`, style queries. |
| `g3: password inputs mask their value` | `<input type=password>` shows bullets; the value lives beside the editor, so layout, painting, hit testing and the clipboard only see the mask. | 13 password inputs. Upstream #482 and #1519 mask at paint time and leave the value in the editor. | Offer as an alternative to #482. |
| `g3: browser defaults for form controls in the UA stylesheet` | Buttons, selects and button-like inputs are border boxes (HTML rendering section); controls get the system font at 13.33px instead of inheriting; 13px checkboxes and radios. | Found by the parity harness: every g3-ui button with a width or height was 2 to 12px too big. | PR to Blitz. |
| `g3: baselines for text inputs, checkboxes and radios` | A text input's baseline is its text's; a checkbox or radio sits on its bottom border edge. | Found by the parity harness: a block holding one 44px input was 48px tall. | PR to Blitz. |

## Stylo

Blitz uses Stylo from crates.io. The `g3` branch patches it (workspace
`[patch.crates-io]`, pinned by `rev`) to
[Gateway3B/stylo](https://github.com/Gateway3B/stylo) branch `g3`, which is
Stylo `v0.25.0` plus:

| Commit | What | Why | Upstream plan |
| --- | --- | --- | --- |
| `Enable container queries in Servo mode behind layout.css.container-queries.enabled` | The `@container` rule, the `container` shorthand and the `cq*` units were compiled for Gecko only (`cfg!(feature = "gecko")` / `engine = "gecko"`). They are now gated on the existing preference. | Without it no embedder outside Gecko can evaluate a container query, whatever `query_container_size` returns. | PR to `servo/stylo`. |
