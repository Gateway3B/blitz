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
| `g3: a recorder of on-screen smoothness for Android devices` | `g3/tools/smoothness.mjs` performs gestures over `adb` and reads when each frame was shown from the compositor (`dumpsys SurfaceFlinger --latency`): frame rate while drawing, share of refreshes missed, longest frames, optionally a screen recording. The engine's own per-frame work is timed headlessly by g3-ui's `native/src/bin/frames.rs`. Results are kept in g3-ui's `docs/native-performance.md`. |
| `g3: find flicker in a recording of scrolling` | `g3/tools/scroll-flicker.py` takes a screen recording (or a folder of captures) and reports, per frame, how far the content moved and what a scroll does not explain, and how thin lines are drawn across all frames. |

## Carried upstream PRs

Oldest first. "Reworked" means the idea was re-applied to current code rather
than the patch.

| PR | What | Why we carry it | Upstream | Conflict notes |
| --- | --- | --- | --- | --- |
| #1826 | `:has()` with invalidation, plus our follow-up `g3: invalidate :has() for :empty and child-index changes of other children` | About 170 `:has()` selectors across the g3 code (133 in g3-ui's stylesheet). Stylo parsed it but it was off | open | Applied cleanly. The follow-up is ours and should go upstream with it. |
| #800 | `:nth-child(An+B of S)` with sibling invalidation | Selectors 4 completeness; it failed our CSS feature probe. No uses in g3-ui today | open | Reworked into `stylo/nth_of.rs` on the current mutator. |
| #1015 (continues #893) | `text-overflow` (ellipsis or string, inline-end side, LTR and RTL) | 37 uses | open | Reworked onto the current inline layout and painter. |
| #1541, #1542, #1546, #1548, #1551, #1552, #1555, #1554, #1553 | Native inline SVG (`svg-native` feature, `DocumentConfig::native_svg`): shapes laid out and painted from the live DOM so CSS `fill`, `stroke`, custom properties, transitions and animations apply; gradients, text, clip paths, masks, images, hit testing | About 400 CSS-styled SVG uses (every icon in g3-ui, g3-charts, the Swift Circuits board chrome). With usvg an inline SVG is a static image that CSS cannot reach. | all open | Two small conflicts with our own work: the `resolve()` container-query loop (the SVG layout pass now runs inside it) and the `node` re-exports. `g3: tests and probes for CSS-styled native SVG` is ours. |
| #1279 (with taffy#1361) | Baselines of inline-block, inline-flex and other atomic inlines when their inline context is only measured (the content of a flex item) | A flex item holding one button or input was taller by the font's descent: g3-ui's shelf header, tab panels, stepper field | open | Reworked. Needs the Taffy fork below. |
| #1798 | CSS transforms in client rects | Rust replacements for scripts measure elements; anchors of popups | open | Applied by hand, 25 lines. |
| #887, #960 | `position: sticky` | 16 uses (sticky headers and toolbars) | open | Reworked: same model, shifts recomputed on every scroll write instead of cached constraints. Not done: sticky table rows, vertical writing modes. |
| #756 | `-webkit-line-clamp` (legacy recipe), with the ellipsis on the last line | 14 uses | open | Reworked on our `text-overflow`. Needs the second Stylo commit below. |
| #1458, #1676 | Input `type` parsed case-insensitively with unknown types as text; number inputs sized as text inputs | email, url, tel, number and search inputs (9 uses) | open | Clean. |
| #1325 | Placeholders are painted | Every g3-ui text field | open | Reworked: painted beside the editor, so height and baseline do not depend on it. |
| #1321 | Single-select `<select>`: closed box, popup list, keyboard, `change` events, form submission | 2 uses | open | Large (2,300 lines), ported with its tests. Not done: `multiple`, `size` > 1, optgroup labels. Adds `DomEventData::Change`, which upstream #1622 and #1623 also add. |

## Our own engine work

| Commit | What | Why | Upstream plan |
| --- | --- | --- | --- |
| `g3: container size queries` | `@container` size queries, named containers, the `container` shorthand and `cq*` units. `resolve()` now alternates style and layout until every size container's content box matches the size its descendants were styled against (`packages/blitz-dom/src/container_queries.rs`). Needs the Stylo patch below. | g3-ui's app shell, pages and headers are query containers (82 `@container` rules across the g3 apps); nothing existed upstream. | One PR to Blitz once the Stylo change is released. Not done: size containment of the container's own intrinsic size (needs Taffy support), `container-type: scroll-state`, style queries. |
| `g3: password inputs mask their value` | `<input type=password>` shows bullets; the value lives beside the editor, so layout, painting, hit testing and the clipboard only see the mask. | 13 password inputs. Upstream #482 and #1519 mask at paint time and leave the value in the editor. | Offer as an alternative to #482. |
| `g3: browser defaults for form controls in the UA stylesheet` | Buttons, selects and button-like inputs are border boxes (HTML rendering section); controls get the system font at 13.33px instead of inheriting; 13px checkboxes and radios. | Found by the parity harness: every g3-ui button with a width or height was 2 to 12px too big. | PR to Blitz. |
| `g3: baselines for text inputs, checkboxes and radios` | A text input's baseline is its text's; a checkbox or radio sits on its bottom border edge. | Found by the parity harness: a block holding one 44px input was 48px tall. | PR to Blitz. |
| `g3: client rects for table rows and row groups` | `getBoundingClientRect()` on a `tr`, `thead`, `tbody` or `tfoot` spans its cells instead of answering 0x0. | Rows have no layout box in Blitz. | PR to Blitz. |
| `g3: :read-only and :read-write`, `g3: :required and :optional`, `g3: :placeholder-shown` | The form pseudo-classes, as element state that follows the attributes and the value. | g3-ui styles fields by them; nothing upstream. | PR to Blitz. |
| `g3: depend on the Stylo and Taffy forks directly`, `g3: round font metrics to CSS pixels (Parley fork)` | The three forks below are git dependencies of the workspace rather than `[patch.crates-io]` entries. | `[patch]` only applies at the root of a build, so every app using this fork would have had to repeat the patches. | Goes away as each fork's change is released upstream. |
| `g3: head elements in a headless DioxusDocument`, `g3: NodeHandle::try_doc_mut` | A `DioxusDocument` puts `document::Style`, `Title`, `Link` and `Meta` in its head without a window providing a document; `NodeHandle` has a non-panicking mutable borrow. | g3-ui inlines its stylesheet from the head on native, and its headless tests and renderer mount the real app; effects reach the document through the handle. | PR to Blitz. |
| `g3: popovers and the top layer` | The `popover` attribute (`auto`, `hint`, `manual`), `BaseDocument::show_popover` / `hide_popover` / `toggle_popover` / `is_popover_open` (also on `NodeHandle`), `popovertarget` buttons, light dismiss and Escape for `auto` popovers, the `:popover-open` pseudo-class, and a top layer: open popovers are laid out against the viewport and painted and hit-tested above everything else, in the order they were opened. | Every g3-ui sheet, dialog, popover and toast sits in a `popover="manual"` layer so it is above the page whatever its ancestors clip or stack; nothing upstream. | PR to Blitz. Not done: `::backdrop`, `beforetoggle`/`toggle` events, `<dialog>.showModal()`, `popover=hint` as its own state. |
| `g3: a scroll container's client rect does not move with its content` | `get_client_bounding_rect` no longer subtracts the node's own scroll offset from its own box (or from the origin of its transform). | Found porting g3-ui's focus handling: a scrolled sheet reported a rect shifted by how far it was scrolled. | PR to Blitz. |
| `g3: flush_layout, a style and layout pass between frames` | `BaseDocument::flush_layout()` resolves style and layout at the animation time of the last frame. | Rust that replaces a script has to measure what it just changed before the next paint, as reading `offsetWidth` does (g3-ui places a popover beside its trigger this way). `resolve(0.0)`, which the script bindings use for it, starts any animation that begins in that pass at time zero. | PR to Blitz, with the script bindings moved to it. |
| `g3: BaseDocument::click, the script-free HTMLElement.click()` | Queues a click on a node as if it had been clicked at its centre; disabled controls and nodes outside the document are not clicked. | A gesture that ends by activating an element (a swipe selecting the next tab) needs the element's own handlers and default action to run. | PR to Blitz. |
| `g3: load and error events on img, as onload and onerror in Dioxus Native` | An `<img>` fires `load` when its image is applied and `error` when the fetch or the decode fails or its `src` is empty; `dioxus-native-dom` delivers them as `onload` / `onerror` (`NativeImageData`). Image fetch failures used to be dropped (`ResourceHandler<ImageHandler>` had no `error`), and the data-URI and asset providers dropped the handler on failure. A response for an `<img>` that has left the document or changed `src` is ignored. | g3-ui's `Img` shows a placeholder until the image settles and a fallback when it fails; `convert_image_data` was `unimplemented!()`. | PR to Blitz. Known gaps: a redirected image is keyed by its final URL and never reaches its `<img>` (predates this); moving an `<img>` fires `load` again. |
| `g3: an image-formats feature, so raster images decode without usvg` | `image-formats` (PNG, JPEG, GIF, WebP), a default feature of `blitz-dom`, `dioxus-native-dom` and `dioxus-native`. | `blitz-dom` enables no formats in `image`; they came from `anyrender_svg` by feature unification, so a build with `svg-native` alone decoded no raster image. Found when g3-ui's `Img` reported every image as failed. | PR to Blitz. |
| `g3: a visible event for elements coming into and going out of view, as onvisible in Dioxus Native` | `BaseDocument::observe_visibility` / `unobserve_visibility` and a `visible` event: what an `IntersectionObserver` with default options reports (viewport root, no margin, threshold 0). Checked at the end of every `resolve`; the target is clipped by each box on its containing-block chain whose `overflow` is not `visible`, then by the viewport. `dioxus-native-dom` observes an element while it has an `onvisible` listener and converts the event to `VisibleData`. | Infinite scroll and lazy content; `onvisible` never fired. | PR to Blitz. Not handled: `clip-path`, `contain: paint`, sub-document frames, rotation is conservative. |
| `g3: a frame with no damage does no box construction and no rounding` | `resolve` skips `resolve_layout_children` when damage propagation finds none, and `round_layout` when the layout pass answered every box from its cache (`LayoutPassState::computed`). | Both walked the whole tree on every frame. On a 300-row list a scrolled frame cost 10.6ms of engine work on a Galaxy Tab A and now costs 3.7ms; an idle resolve went from 156us to 6us on a desktop. Found by g3-ui's frame timer. | PR to Blitz. |
| `g3: on a phone a pointer of unknown source is a finger` | On Android and iOS `PointerSource::Unknown`, `ButtonSource::Unknown` and `PointerKind::Unknown` are a finger rather than a mouse. | Android gives no tool type to the touchscreen events `adb shell input`, UI Automator and accessibility services inject (up to Android 11). As a mouse, a swipe selected text instead of scrolling: nothing automated could scroll, and the first on-screen measurements were of a list that never moved. | PR to Blitz; better still, winit's Android backend could use the event's source. |
| `g3: layout on device pixels and scrolled content at whole ones` | Final layout is rounded to the viewport's device-pixel grid (`taffy::round_layout_to_grid` at the scale factor, and the same in the writing-mode rounding) instead of to whole CSS pixels, and paint draws scroll offsets at whole device pixels. | The flicker seen scrolling a list on a Galaxy Tab A (1.5x). A 1px border is one device pixel, 2/3 of a CSS pixel; rounded to whole CSS pixels it came out 0 or 1 by row, so separators were missing on some rows. Edges on half device pixels, and scroll offsets at fractions of one, antialiased every line differently on every frame. Recorded: 156 missing and 274 faint separators in 95 frames before, none after. | PR to Blitz, with the Taffy change. Not done: positioned boxes inside a scroll container are still placed at the exact offset. |
| `g3: a touch that starts scrolling releases :active` | When a finger's movement turns into a pan, the element it pressed stops matching `:active`. | A pressed row with `transform: scale(0.995)` stayed scaled, and its edges off the pixel grid, for the whole scroll. Browsers release it when a touch becomes a scroll. | PR to Blitz. Browsers also send `pointercancel` then; not done here, because a pull-to-refresh that listens for moves at the top would lose them. |
| `g3: square boxes reach the renderer as rects` | The user-agent stylesheet no longer gives `button` and the button-like inputs `border-radius: 1px`. A solid border with square corners and one colour is filled as up to four rects; with more than one edge, only when every edge lands on whole device pixels (no seam where two antialiased rects meet). | Browsers compute `border-radius: 0px` for a button (the rounded native look comes from the theme, and goes when an author styles it). With the radius, every styled button (each row of a g3 list) was a rounded rect, so its background and its `border-bottom` were rasterised as paths: on a Galaxy Tab A, 6 of the 15ms a frame spent building the scene of a scrolling list. After: 11.6ms. | PR to Blitz, both halves. |
| `g3: isolation draws an offscreen group only around blending` | `isolation: isolate` pushes its layer only when an element inside it has a `mix-blend-mode` other than `normal`. The damage pass keeps a list of such elements, the way it keeps the sticky boxes (`blitz-dom/src/blending.rs`). | Without a blending element inside, the group composites to exactly what drawing its content directly gives, but drawing it offscreen is a second copy of every pixel under it. g3-ui's app root is isolated: on a Galaxy Tab A the GPU took 28ms a frame scrolling a list, and 14ms after (34 frames a second to 59). Browsers keep such a group as cheap as a stacking context. | PR to Blitz. |
| `g3: SVG layout only on passes that moved a box or damaged something` | `resolve` skips the SVG layout pass when layout changed no box and nothing is damaged, and an SVG root whose content box is the size it was laid out for, with no damaged descendant, is not looked at again. | The pass visited every SVG root each frame: 300 list rows with an icon each were a quarter of a millisecond a frame of scrolling on the tablet, for nothing. | PR to Blitz. |
| `g3: two frames in flight on the hybrid GPU renderer` | Dioxus Native asks the `vello_gpu` renderer for a maximum frame latency of 2. | With 1, the CPU waits for the GPU before building the next frame. Scrolling a list on a Galaxy Tab A, one in flight missed 5 to 6% of refreshes, two missed 1 to 2%. Costs a frame of input latency. | PR to Blitz, or a default in AnyRender. |
| `g3: paint-times` | A `blitz-paint` feature (and part of Dioxus Native's `log-frame-times`) that times every renderer call `paint_scene` makes and prints a line a frame by kind: rect fills, rounded fills, path fills, strokes, glyph runs, clips, layers. | On a 32-bit Android device the profiler cannot unwind into Rust, so this is how a frame's paint time is attributed to the CSS that caused it. | PR to Blitz, if upstream wants it. |
| `g3: the renderer crates from the AnyRender fork, with glyph caching` | Every AnyRender crate is a git dependency on the fork below, and Dioxus Native turns on the hybrid renderer's glyph atlas. | The fork's two fixes are what a phone's GPU needs, and without the atlas every glyph of every frame was rasterized again on the CPU (half of a frame's build time on a Galaxy Tab A). An app with its own `anyrender` dependency has to take it from the fork too. | Goes away as the fork's changes are released; the glyph caching default is a PR to Blitz. |

## Stylo

Blitz uses Stylo from crates.io. The `g3` branch depends instead (workspace
git dependencies, pinned by `rev`) on
[Gateway3B/stylo](https://github.com/Gateway3B/stylo) branch `g3`, which is
Stylo `v0.25.0` plus:

| Commit | What | Why | Upstream plan |
| --- | --- | --- | --- |
| `Enable container queries in Servo mode behind layout.css.container-queries.enabled` | The `@container` rule, the `container` shorthand and the `cq*` units were compiled for Gecko only (`cfg!(feature = "gecko")` / `engine = "gecko"`). They are now gated on the existing preference. | Without it no embedder outside Gecko can evaluate a container query, whatever `query_container_size` returns. | PR to `servo/stylo`. |
| `Enable -webkit-line-clamp in Servo mode behind layout.css.webkit-line-clamp.enabled` | The `-webkit-line-clamp` shorthand, `-webkit-box-orient` and the style adjustment for the legacy recipe, behind a new preference that is off by default. | Blitz implements the clamp in layout. | Same change as `DioxusLabs/stylo#13`; PR to `servo/stylo`. |

## Taffy

[Gateway3B/taffy](https://github.com/Gateway3B/taffy) branch `g3` is Taffy
`v0.16.1` plus:

| Commit | What | Why | Upstream plan |
| --- | --- | --- | --- |
| `Request and cache baselines in ComputeSize passes (DioxusLabs/taffy#1361)` | The upstream PR squashed onto the release: `LayoutInput::requested_baselines`, baselines stored with cached measurements. | Carried Blitz PR #1279 needs it. | Upstream PR is open. |
| `Flex: a container's baseline comes from its startmost item even when that item has none` | css-flexbox 8.5: the baseline is the first item's, synthesized from its border edge if it has none. The PR skipped ahead to the first item that has one. | A sortable table header whose button starts with an icon was 3.4px shorter than in Chrome. | Comment on taffy#1361, or a follow-up PR. |
| `Round layout to a grid: device pixels for a scaled display` | `round_layout_to_grid(tree, node, grid)` rounds every edge to multiples of `1/grid`; `round_layout` is the grid of 1; `TaffyTree::set_rounding_grid`. | Blitz rounds to device pixels with it (see above). | PR to `DioxusLabs/taffy`. |

## Parley

[Gateway3B/parley](https://github.com/Gateway3B/parley) branch `g3` is Parley
`v0.14.0` plus:

| Commit | What | Why | Upstream plan |
| --- | --- | --- | --- |
| `Round font metrics to unscaled pixels when quantizing` | A font's ascent, descent and line gap are rounded to whole unscaled (CSS) pixels rather than device pixels. Positions are still rounded to device pixels. | Blink and WebKit do this, so `line-height: normal` gives the same layout at every scale factor. At 2x, 37 of 100 g3-ui gallery pages matched Chrome before and 74 after. | PR to `linebender/parley`. |
| `Use the published parlance crate` | The workspace's `parlance` dependency has no `path`. | As a git dependency the fork brought a second copy of `parlance`, whose types did not match the ones Stylo uses. | Fork only. |

## AnyRender

[Gateway3B/anyrender](https://github.com/Gateway3B/anyrender) branch `g3` is
the commit the released crates were published from (`5d59eae`: `anyrender`
0.15.1, `anyrender_vello_gpu` 0.12.1, `wgpu_context` 0.11.0) plus:

| Commit | What | Why | Upstream plan |
| --- | --- | --- | --- |
| `wgpu_context: never ask for more than the adapter has` | The default limits are lowered to the adapter's own where those are worse. | Requesting more than the GPU has fails outright: on a Mali-G71 (4 color attachments, the default asks for 8) the app panicked before its first frame. | PR to `DioxusLabs/anyrender`. |
| `vello_gpu: print the GPU's time for each frame with log_frame_times` | Timestamps around a frame's commands, read back a frame or two later and printed as `gpu: N ms` (asks for `TIMESTAMP_QUERY_INSIDE_ENCODERS`, does not require it). | The CPU phases cannot show when the GPU limits the frame rate: on a Galaxy Tab A it took 28ms a frame while the CPU needed 14, which is how the offscreen isolation layer was found. | PR to `DioxusLabs/anyrender`. |
| `vello_gpu: do not wait for the GPU after presenting a frame` | The hybrid renderer polls the device after presenting instead of blocking until it is idle. | That wait was 50 to 70ms a frame on a Galaxy Tab A whatever was drawn: 9 frames a second. The swapchain already paces presentation. | PR to `DioxusLabs/anyrender`. Check on desktop that nothing relied on the wait. |
