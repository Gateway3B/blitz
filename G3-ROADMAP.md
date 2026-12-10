# G3 roadmap: one codebase, WebView today, native tomorrow

This fork exists to get g3 apps (g3-ui, g3-route-transitions, g3-charts, Swift
Circuits and the rest) running on Dioxus Native (Blitz) from the same RSX and
CSS that drive the web and the WebView builds, with native performance on
Windows, Android and iOS.

Background: `swift-circuits/docs/webgl-renderer-spike-2026-12-05.md` (why the
WebView's per-frame redraw is the cost we can't engineer around) and
`swift-circuits/docs/blitz-readiness-audit-2026-12-05.md` (what our code uses
that Blitz lacked on 2026-12-05).

## Rules of the road

- **Branches.** `main` mirrors `DioxusLabs/blitz` `main`, untouched. `g3` is
  `main` plus the commits listed in [G3-PATCHES.md](G3-PATCHES.md). Each
  upstream PR we carry is one squashed commit titled
  `g3: <what> (DioxusLabs/blitz#NNNN)`; our own work uses `g3: <what>`.
- **Upstream is a source, never a target.** We do not open PRs to Blitz,
  Stylo, Taffy, Parley or AnyRender. Changes flow one way: rebase `g3` onto
  upstream `main` and carry upstream's open PRs. Before building a feature,
  search them (`gh pr list --repo DioxusLabs/blitz --state all --search
  <feature>`; in December 2026 there were 418 open PRs, covering most of our
  gaps) and carry and test those rather than rewriting them.
- **Fix the engine, not the app.** If our CSS is valid and a browser renders
  it, the fix belongs in Blitz. App and library code changes only where it
  relied on JavaScript or a browser-only API.
- **One code path where Dioxus offers one.** Prefer Dioxus's renderer-neutral
  APIs (`onmounted` and `MountedData`, `onresize`, `onvisible`, signals,
  `dioxus-timers`) over `document::eval`. JavaScript stays only behind the
  WebView/web side of a `native` feature split, never in shared logic.
- **Feature flag.** Libraries and apps keep the WebView as the default and add
  a `native` cargo feature that switches the renderer to Dioxus Native. Both
  must keep building and passing tests on every commit of the `native-blitz`
  branches.
- **Evidence.** Every engine change needs a WPT result or a
  `tests/blitz-tests` case; every app-level claim needs a screenshot or a
  measurement on a device. Record numbers in the docs, with the device.
- **Respect upstream's AGENTS.md** where it is about the code (no AI
  co-author trailers in this repo, one feature per commit). Fixes for
  Taffy/Parley/Stylo/AnyRender go on our forks of them, listed in
  G3-PATCHES.md.

## Workstreams

Status key: ☐ not started · ◐ in progress · ☑ done (with where the evidence is).

### W0 — Foundation
- ☑ Fork `DioxusLabs/blitz` to `Gateway3B/blitz`, `g3` branch, this file.
- ☑ Builds and renders on Windows: the CPU renderer (`g3_render`, the test
  suite: 683 tests pass on `g3`) and the GPU renderer in a window (g3-ui's
  gallery, `g3-ui/native`).
- ☑ Parity harness (see "Parity" below).
- ☑ WPT checkout at `wpt/WPT_COMMIT` for engine work: `Projects/wpt`, shallow
  at the pinned commit. Results per run are kept in `Projects/wpt-results`
  (`compare.py old.json new.json lost.txt` lists what changed). On 2026-12-07,
  css, svg and html/rendering at `705f393a6`: upstream `56fe76f18` passes
  19,832 tests (130,987 subtests), `g3` 20,414 (134,456): 665 more pass and 83
  fewer (see "WPT regressions" in W2).
- ☑ Carry the still-relevant patches from the October `blitz-exp` experiment.
  Shift+wheel, Android night mode (and following a switch while running) and
  ending the process when Android starts a second Activity are carried; so is
  upstream #699, hit testing that skips nodes removed since the last resolve.
  Already on `g3`: hit testing in border-box coordinates, rustls with bundled
  roots on Android, redirected images, and the guard against a state-only
  snapshot's missing attributes (the Stylo fork's `get_attr`). Transforms in
  `getBoundingClientRect` is upstream #1798.
- ☑ A `Cargo.lock` on `g3` that matches the Stylo, Taffy and Parley forks,
  made without the local path overrides.

### W1 — Carry upstream PRs for audited gaps
| Gap (uses in g3 code) | Upstream PR(s) | Status |
| --- | --- | --- |
| CSS `fill`/`stroke`/… on inline SVG (~400) | native SVG stack #1541–#1555 | ☑ on `g3`; `svg-css` probe 26/26 |
| `:has()` (~170), `:nth-child(of)` | #1826, #800 | ☑ on `g3`; `selectors` probe 29/29 |
| `text-overflow` (37) | #1015 | ☑ on `g3` |
| Baselines of inline boxes in measured contexts | #1279 + taffy#1361 | ☑ on `g3` |
| `position: sticky` (16) | #887, #960 | ☑ on `g3`; scrolled behaviour covered by 15 tests |
| `-webkit-line-clamp` (14) | #756 | ☑ on `g3`; `text-layout` probe 11/11 |
| Password inputs (13) | (#482, #1519) | ☑ on `g3`, our own implementation |
| Input types, placeholders, `<select>` (2), `:required`, `:read-only`, `:placeholder-shown` | #1458, #1676, #1325, #1321 | ☑ on `g3`; `forms` probe 30/30. Left: `<select multiple>`, optgroup labels |
| Transforms in client rects | #1798 | ☑ on `g3` |
| Margin, border and padding on non-atomic inlines | #1018 | ☑ 2026-12-07. The inline sides take up space and wrap as in browsers, and each line's part of the box is painted by the normal background and border painters and is what client rects, `offsetTop`/`offsetLeft` and `scrollIntoView` use. The six DioxusLabs/parley#83 commits were reworked onto the Parley fork's 0.14 line breaker: each edge is glued to its span's first or last character. Text is shaped apart only at spans with edges, and Blitz asks for a box for every span (`StyleRunBuilder::push_span_style`). Tests: 63 inline tests in `tests/blitz-tests` (the PR's 15 included), 553 in Parley. Gallery parity at 2x: 9 pages closer to Chrome, none further (e.g. progress.md 0.46% → 0.02%). |
| IME composition | #1086, #1513, #844 | ◐ Android: the fork's own keyboard bridge (composing, commit, delete around the caret, the field's keyboard kind). Swift Circuits on the emulator: tapping the email field opens Gboard's email layout and taps on its keys type into the field (2026-12-07). Desktop IME (winit's preedit) not checked. |
| Android: safe-area insets, fling, soft keyboard, accessibility | #370, #1646, #1272, #1633, #1539 | ◐ Safe areas, the soft keyboard and flings are our own (W2, W3). Accessibility: #1539 and #842 carried and extended (2026-12-07, see W6). |
| Frame pacing to display refresh | #1311 | ☐ Low priority: g3's renderer (vello_gpu) presents with vsync, so an animation already runs at the display's rate (60 fps measured on the emulator, 59–60 on the Tab A); the PR is for the CPU renderers, which redraw as fast as they can. It conflicts with the fork's shell. |

### W2 — Original engine work (nothing upstream yet)
- ☑ **Container queries** (`@container`, `container-type`, named containers,
  `cq*` units; 82 rules, the g3-ui app shell depends on them). On `g3`;
  `container-queries` probe 32/32 as in Chrome. Needed a Stylo patch
  (`Gateway3B/stylo`). Left: size containment of the container's intrinsic
  size (Taffy has no `contain: size`), WPT numbers.
- ☑ Browser defaults for form controls (border-box buttons, 13.33px system
  font) and baselines for inputs, checkboxes and radios. Found by parity.
- ☑ **`line-height: normal` at scale factors other than 1.** Parley rounded a
  font's ascent, descent and line gap to device pixels; Chrome and Safari
  round them to CSS pixels. At 2x a 12px Times line was 13.5px in Blitz and
  15px in Chrome. Fixed in the Parley fork: gallery pages matching Chrome at
  2x went from 37 to 74 of 100 (mean difference 1.6% to 0.4%).
- ☑ Client rects for table rows, and for the content of a native `<svg>`
  (its bounding box through the transforms above it), which the test
  harness now uses to click a shape by selector.
- ☑ Table widths, matched to Chrome (headless, the cases in
  `table_widths.rs`): in the automatic layout a table with a width grows to
  what its columns need (its used width is the larger of that width and its
  minimum, measured with its width set aside), and a first-row cell's
  `width` is its column's preferred width, `minmax(min-content, width)`,
  which a narrower table shrinks; the cell itself lays out as `width: auto`
  (`NodeFlags::WIDTH_IN_TABLE_COLUMN`). Widths on later rows' cells and on
  `<col>` are still rigid.
- ☑ An inline-block whose content ends in an `overflow: hidden` block sits on
  that block's bottom edge (CSS 2 §10.8.1; measured in Chrome: not on the
  text inside, not below the inline-block's padding), through a wrapper too;
  a later line still gives the baseline. In the Taffy fork's block layout.
- ☐ Default width of a text input (`size` attribute; 300px today, about 20
  characters in browsers) and of a textarea's rows with `line-height: normal`.
  Chrome: `size` (20) × the font's OS/2 average character width, plus its
  maximum minus its average; needs those metrics from the field's font.
  g3's fields set their width, so this matters for unstyled pages only.
- ☑ `overflow: auto` (scrollbars only when content overflows; overlay
  scrollbars, so no gutter): test `overflow_auto_scrollbar`.
- ◐ Scroll snap (`scroll-snap-type`/`-align`/`-stop`): a touch pan glides onto
  a snap position, starting at the fling's speed; since 2026-12-07 a wheel or
  keyboard scroll settles on the nearest position once it stops (tests in
  `scroll_snap.rs`, `keyboard_scroll.rs`). Left: programmatic scrolls,
  `scroll-padding`/`scroll-margin`, the viewport.
- ☑ Keyboard scrolling (2026-12-07): arrows, Page Up/Down, Space and Home/End
  scroll the focused element's scroller, or the one under the pointer, or the
  viewport; fields, selects and ranges keep their keys. There was none: a
  desktop native page did not move with the keyboard.
- ☑ Scroll-driven animations (`scroll()`, `view()`) and 3D transforms,
  flattened with the parent's `perspective` (the picker wheel's tilt). Left:
  named timelines, `animation-range`.
- ☑ Input types `email`/`url`/`tel`/`number`/`search` as text inputs with the
  right soft keyboard: a focused field reports its `inputmode`, or else its
  `type` (`ShellProvider::set_text_input_kind`), which Android's input
  connection and winit's IME purpose follow; passwords get no suggestions
  (test `text_input_kind`; a number field opens the numeric keypad on the
  emulator).
- ◐ `<audio>`/`<video>`: sound since 2026-12-08. blitz-dom keeps each
  element's HTMLMediaElement state and fires its events (loadstart through
  ended, timeupdate from the provider's ticks, error); a `MediaProvider`
  (blitz-traits) decodes and plays, and blitz-shell's `media` feature
  (dioxus-native `media`) is one on rodio: MP3, AAC in MP4, Vorbis, WAV,
  FLAC, on one thread that owns the output. `autoplay`, `loop` and `muted`
  work; apps drive the rest with `BaseDocument::media_*` or Dioxus Native's
  `MediaHandle` (from `onmounted`) and get `onplay`, `ontimeupdate`, ... Tests
  `media_events` (a fake provider) and blitz-shell's provider tests (a
  generated WAV, played on this machine's output). On the Tab A the latency
  probe's `media` feature (a second of tone, muted) opens an AAudio stream
  and gets loadedmetadata, play, playing, timeupdate and ended on time.
  ◐ **Video frames** (2026-12-08): a `<video>` shows its poster, then the
  provider's current frame as its image (laid out and fitted as an `<img>`).
  blitz-shell's `video` feature decodes an MP4's H.264 track: MediaCodec on
  Android (the Tab A's hardware `OMX.Exynos.avc.dec`), OpenH264 elsewhere.
  Tests: `video_frames` (a fake provider: poster, frames, sizes) and
  blitz-shell's decoder tests against ffmpeg's decoding of a High-profile
  clip with B-frames (pixels of the first picture and of a seek to 1 s). On
  the Tab A (latency probe `--features video`, 640x360 at 30 fps drawn at
  1200x679): first 23.4 frames a second reached the screen (13 of 48 gaps
  over 40 ms). Three fixes (2026-12-08): the renderer converted every frame
  pixel by pixel before uploading it (9 ms of the main thread; now uploaded
  as it is, AnyRender `637182c`); its damage patch for the video was
  2048x1024 and slower than drawing into the frame (16 to 8.3 ms of GPU,
  AnyRender `db2b1ef`); and decoding shared a thread with showing, so the
  hardware decoder's bursts left 50 to 90 ms holes (now two threads). After:
  30 frames a second, most gaps exactly two refreshes, GPU 8.3 ms and `cmd`
  3.8 ms a frame; left, a one-refresh stumble on some heavier frames and a
  100 ms hole where the clip loops. The g3-ui gallery's long list, checked
  after the patch change (thin-LTO build): swipes 58.6–59.4 fps, 1–2% missed;
  flings 58.3–59.1, 2–3%.
  ◐ **DASH streaming** (2026-12-09): a `<video>` whose `src` is a DASH
  manifest (MPD, on-demand profile: one fragmented MP4 per representation
  with a `sidx`, as YouTube serves) plays while it downloads. blitz-shell
  picks the tallest H.264 stream up to 720p at 30 fps (pictures are converted
  and uploaded on the CPU) and the richest AAC up to 192 kb/s, reads each
  file's `moov` and `sidx` in one ranged request, and fetches segments two
  ahead of the one in use (`media/{dash,fetch,fmp4,stream,sound}.rs`). Sound
  is decoded with symphonia into a queue a rodio source pulls from; it plays
  silence while the queue is dry without counting it, and the pictures follow
  that clock, so both wait for data together. Tests: an ffmpeg clip in
  fragments (index, segments, seek, the tone, the end, a manifest through the
  provider). First user: tawny's native player, which builds the manifest
  from the session's tracks as a `data:` URL. On the Tab A (Big Buck Bunny,
  480p at 30 fps, `log-video`): first 24 pictures a second shown and 5
  skipped, because the sound clock moved a 2048-sample chunk at a time and
  pictures came due in pairs; with the clock moving through each chunk, 29.5
  shown, 0–2 skipped in 5 s, none more than a frame late (`d31c5fab5`).   `playbackRate` (2026-12-09, `dfbc64ef7`): the pictures' clock runs at
  the rate and streamed sound is time-stretched (WSOLA) so its pitch holds;
  a whole file's sound goes through rodio's speed, pitch and all. At 2x on
  the Tab A 44 of 60 pictures a second are shown. Not yet: SegmentTemplate
  and live manifests, HLS, switching quality while playing, VP9 and AV1,
  Opus; a progressive file is still fetched whole. Uses (2026-12-07): keyscribe's score and passage
  playback and its camera preview, tawny's video player, all driven by page
  scripts through data attributes, so each still needs its scripts ported to
  the Rust API.
- ◐ View Transitions (same-document, level 1), so g3-route-transitions' CSS
  and logic run unchanged on native (W4). There is no script, so the entry
  point is a Rust `start_view_transition` with the update as a callback.
  Phases:
  1. ☑ Stylo (fork): Servo pseudo-elements `::view-transition`,
     `-group(name|*)`, `-image-pair(..)`, `-old(..)`, `-new(..)`, carrying
     the name as Gecko's do; `view-transition-name` on.
     `BaseDocument::view_transition_pseudo_style` computes one's style
     (test `view_transition`).
  2. ☑ Capture: every element with a `view-transition-name` (and the root)
     gives its border box, its transform to the page, and a recorded paint
     of its old state (AnyRender's recording `Scene`).
  3. ☑ The pseudo-element tree after the update, styled by Stylo, with the
     UA rules and the group's generated keyframes (old box to new box).
  4. ☑ Paint: old images replay their scenes; new images paint the live
     element, which paints nowhere else while the transition runs; end
     when the pseudo-elements' animations finish.
     Tests `view_transition` (the tree, its animation, its end) and
     `view_transition_paint` (pixels: old state held, the group moving and
     cross-fading, the new page after). Hits go to the root element while a
     transition runs, as the overlay covers the page. Not yet: an element's own transform is
     drawn in its image rather than moved to its group; `mix-blend-mode:
     plus-lighter` between old and new images.
  5. ☑ g3-route-transitions calls it under `native` (its branch
     `native-blitz`; g3-ui's `native` turns it on with `transitions`), through
     dioxus-native-dom's new `DocumentHandle`. The native gallery's
     Transitions page runs it on the Android emulator (a recording shows the
     Material back motion fade through, frame by frame); the transition runs
     in a task of its own, since navigating drops the handler's task.
  The old and new states are captured at the next style and layout pass
  after the calls, as the spec does, so a caller need not resolve first.
  The stylesheet needs no view-transition classes, `@view-transition` or
  `:active-view-transition`.
- ☐ SVG gaps found with Greenside's logo (2026-12-08): an SVG file in an
  `<img>` is one still picture (usvg runs none of its CSS animations; an
  app that wants the animation draws the SVG inline, as Greenside's loading
  screen now does), and the inline painter (`svg-native`) draws no
  `filter` (the logo's drop shadow is missing inline). Apps showing SVG
  files in an `<img>` need `svg-usvg` beside `svg-native`, with
  `with_native_svg(true)` for their inline SVG.
- ☑ `paint-order` (stroke under the fill, for label halos) and
  `transform-box` (`fill-box` turns a shape or group about its own bounding
  box; `view-box` percentages resolve against the viewport; on a CSS box
  `fill-box` is the content box), with pixel tests in `native_svg.rs`.
  Stylo's Servo build parses `fill-box`, `border-box` and `view-box` only.
- ☑ `env(safe-area-inset-*)` values on mobile (Android: edge to edge).
- ◐ `filter` on the default renderer. Vello draws only flood, blur, drop
  shadow and offset filters (its `unimplemented!()` covers the rest, even on
  its main branch), so `brightness()` (about 200 uses across the g3 apps, 12
  in the route transitions' dimming), `grayscale()`, `invert()`, `saturate()`
  and the others drew nothing. ☑ 2026-12-07: they are drawn by changing the
  colors painted (`blitz-paint/src/color_filter.rs`): each is an affine map of
  color that keeps alpha, which commutes with compositing, so it is exact up
  to clamping. `opacity()` is the element's opacity. Tests `color_filters.rs`;
  WPT filter-effects 230 → 235. Images inside are filtered on the CPU and the
  last 24 kept (by image and rounded matrix). Not done: color filters in
  `backdrop-filter`, blur on the CPU renderer's backdrop.
- ◐ **WPT regressions against upstream** (83 tests upstream passes and `g3`
  failed, 2026-12-07). Rendered on both builds and compared: 64 are false
  passes upstream (it drew the reference wrong too: inline margins ignored,
  absolutely positioned boxes under `opacity` not drawn, 3D transforms and
  placeholders ignored), so they now show real gaps: `text-autospace` (18),
  `@scope`, `::slotted`, typed `attr()`, `invert()` on images, 3D rendering
  contexts. 13 were real; fixed: size containers made themselves the
  containing block of positioned descendants (2 tests), unprefixed
  `line-clamp` was dropped, a fixed box hoisted into a fixed scroll box was
  clipped by it. Left: `transform-style: preserve-3d` (g3 uses none), ruby
  and an abspos static position next to negative inline margins, `clip-path`
  on a split inline, scrolling to an anchor in an empty relative span, a
  baseline next to an orthogonal flow, `<select multiple>`.
  Full run on 2026-12-08 (`css svg html/rendering`, 38,259 tests) after
  the night's text, hit-testing and damage work: 20,559 passing, as on
  2026-12-07; one test each way, both from 2026-12-07's image color filters
  (`b688fe44f`): `hidpi-invert-filter-background` now passes, and
  `dynamic-filter-changes-001` fails because its reference now draws the
  inverted image while the test's `onload` handler (which adds the filter
  class) does not take effect under the script runner; the engine inverts
  the image when the class is added (checked headlessly). Before, neither
  side was filtered and they matched by accident.

- ☑ Popovers and the top layer, opened from Rust (`BaseDocument::show_popover`):
  every g3-ui overlay sits in a `popover="manual"` layer. Left: `::backdrop`,
  the toggle events, `<dialog>.showModal()`.
- ☑ Head elements (`document::Style`, `Title`) in a headless `DioxusDocument`.

### W3 — g3-ui on native
- ◐ `native` feature in the library: the stylesheet, the shell's width class,
  the root theme colors, the overlay top layer (`layers.js`) and overlay
  keyboard focus (`focus.js`) and popover placement (`popover.js`) are done
  in Rust, with behaviour tests on a bottom sheet, a menu and a select.
  Since then tooltips, images, infinite scroll, the bottom sheet drag,
  pull to refresh, tab swipes, picker wheels, swipe rows, horizontal strips,
  the rating and the clock dial, each tried on the emulator (g3-ui
  `docs/native.md`), and reorder in rows and grids. `sheet_keyboard.js` needs
  no port on Android (the shell fits the window above the keyboard). Left:
  right-to-left swipe rows, and iOS's keyboard height in the shell. Also
  found: focus a script moved always showed a ring (`:focus-visible`); it now
  follows the last input as browsers do (test `focus_visible`). Found on the way: a style property set from Rust asked for no frame,
  so a swipe row stopped on screen after its first move (fixed, test
  `style_property_redraw`).
- ☐ CSS anchor positioning (`anchor-name`, `position-anchor`,
  `position-area`, `position-try-fallbacks`, `anchor-size()`). It would
  replace the popover placement code on native and, where browsers have it,
  `popover.js` on the web, with the same stylesheet. Stylo parses it for
  Gecko only; the layout is ours to write.
- ☐ Interactive parity: drive the same clicks in Chrome (the web playground)
  and in the native gallery and compare, so open overlays are compared too.
- ◐ Smoothness is measured and recorded, not assumed: the engine's work per
  frame headlessly (also on the device's own CPU over `adb shell`) and the
  frames that reach the screen from the compositor (`g3/tools/smoothness.mjs`).
  Numbers live in g3-ui's `docs/native-performance.md`.
- The Galaxy Tab A (2019, 32-bit Android 11, Mali-G71) is a test device,
  not a target (2026-12-07): few users run 32-bit Android, but a slow GPU and
  a 32-bit build show bugs first. What it shows is fixed when the fix is
  general (a black window on resume, a full repaint per frame); work that
  would only make this tablet faster is not pursued. arm64 phones are what
  ships.
- ☐ **Black bands on the Tab A's display** — parked (2026-12-08): only this
  32-bit, low-end tablet shows them, not the user's phone, and nothing in
  normal builds changed for them (the switches and the probe are diagnostic
  builds only). Seen by eye and in a phone's video: flinging the gallery's long list by finger, and while
  Greenside opens, ragged black bands cross the whole screen (the sidebar
  too) for a frame at a time; the faster the fling, the higher they sit.
  Stock apps on the same tablet stutter but never band. What is known:
  - Every frame the app makes is right: vello_gpu's `probe` (paint-skip
    list, `log_frame_times`) read back three pixel columns of all of them
    during 481 scroll moves while bands were seen, and found no dark run;
    the compositor's timings show no frame shown before it was ready, and
    `screenrecord` never shows a band. So the black is added after the
    app, on the way to the panel.
  - Painting the list whole instead of moving the kept frame (`no-shift`)
    makes them go; drawing the move with a render pass instead of a copy,
    one frame in flight instead of two, and the old patch rule do not. They
    do not come with `adb` injected swipes, only with a finger (which also
    starts Samsung's input booster).
  - Likeliest: the display controller underruns, starved of memory as the
    app moves about four times what a stock app does per frame (the move
    reads and writes the list, about 6 MB each way, and every frame is
    copied whole from the kept texture into the window's buffer, 9 MB each
    way), perhaps while the booster changes the memory clock.
  - If picked up: draw into the window's own buffers and drop the whole-frame copy
    (track per buffer what changed since it was last drawn, as Android's
    renderer does with buffer age), which also halves a scroll's traffic;
    then check by finger again.
- ☑ **Black screen when the app comes back** (2026-12-07, the tablet): every
  resume rebuilt vello_gpu's pipelines, about 1.2 s with the window black. The
  renderer now keeps them across a suspend (AnyRender fork): the first frame
  comes 150 ms into the resume, 380 ms after `am start` by SurfaceFlinger's
  frame times. A cold start keeps the driver's compiled pipelines in
  `files/gpu-pipelines` (Vulkan pipeline cache): first frame 2.2 s → 1.73 s
  (3 runs each). A 22 s screen recording of use (navigation, a lesson,
  scrolling, Home and back) has no black frame. Left: Android shows the window
  before its first frame (NativeActivity reports it drawn at once), a gap of
  about 140 ms here; holding the task snapshot until then needs
  android-activity and winit to wait for the first present.
- ◐ **Transitions onto a heavy page run at 3 to 5 frames a second** on the
  tablet (home → Themes: 230 to 400 ms a frame, the new page's 1,491 glyphs and
  82 layers painted again each frame), so the Material fade-through's empty
  middle stays on screen for a whole frame and reads as a flicker. Now each
  view-transition image is drawn from a texture made once (W2, AnyRender's
  `render_to_resource`); a new image is made again only when its element
  changes. On the emulator (same APK, `paint-skip textures` for the old way,
  3 runs each) the transition's frames paint in 22 to 27 ms on average
  instead of 45 to 59, take 44 to 47 ms instead of 62 to 80, and 13 to 16 of
  them reach the screen instead of 11; between the two capture frames paint
  is 0.1 to 1.6 ms. What remains is restyling the animating pseudo-elements
  (10 to 15 ms) and the capture frames.
  On the tablet the textures do not raise the frame rate onto Themes (8
  frames in 1.6 s either way): its theme previews animate, so the new image
  changes every frame and is painted live after three remakes, about 350 ms a
  frame there. What removed the flicker is starting the animations on the
  frame after the tree's first paint (W2): before, that paint outlasted the
  300 ms animation and the frame shown was the empty middle of the
  fade-through; now Themes fades in over the old page
  (`swift-circuits/target/compare/transition-before-after.png`, top before,
  bottom after). Left: a frame rate worth having onto a live page on this
  GPU, and a phone.
- ◐ **60 frames a second on a Galaxy Tab A (Mali-G71).** Scrolling the
  gallery's 300-row list runs at 59 to 60 frames a second (1 to 2% of
  refreshes missed), from 34. It started at "panics before the first frame",
  then 9. What it took, each found by measuring on the device:
  - ☑ the app root's `isolation: isolate` was drawn offscreen every frame,
    a second copy of every pixel: the GPU took 28ms a frame, 14 without;
  - ☑ the user-agent stylesheet rounded every `<button>` by 1px, so each
    list row's background and border were paths (6 of 15ms of scene
    building);
  - ☑ the SVG pass visited every icon of the page each frame;
  - ☑ two frames in flight instead of one.
  Still to do:
  - ◐ measure the other pages and animations (2026-12-08, md mode, the
    whole gallery): the spinner runs at 60.1 fps, none missed, in three
    2 s runs. A bottom sheet opens at 54 fps once its damage is clipped as
    a rectangle (W2 response time). A select's list answers in 89–111 ms
    and then animates at ~50 fps: after the release two style passes (14
    and 4.6 ms, the select placing its list) run before the first redraw,
    whose scene takes 11 ms to paint (the list's text, first drawn), so it
    is submitted 64 ms after the release; each later frame restyles for
    3–4 ms and paints for 7–8. Headlessly the same frames restyle in
    0.05–0.12 ms (`frames --filter gallery-select-open --width 800
    --height 1280`, g3-ui), so the tablet's CPU, not a whole-document
    restyle. A tab switch answers in 55 ms and slides at ~58 fps (20 frames
    in 390 ms); an accordion section in 48 ms, ~57 fps. Frames with two
    damage rectangles clipped as a path: rectangles close together are now
    their bounding box (W2), median GPU 13 → 12 ms for the tabs. A side
    sheet opens at ~49 fps (52 frames over 1.06 s), GPU-bound (16 ms a
    frame, 20 at the 90th percentile) as its backdrop fades over up to 83%
    of the window: every frame repaints the page under it, which only
    compositing the backdrop as a layer of its own would avoid (the same
    layers that scrolling wants). Left: the iOS-mode gallery;
  - ◐ do not redraw what did not change: Blitz's paint damage and
    vello_gpu's kept frames paint only the changed rectangle (a wheel flick
    7% of the window, a toggle 1%) and skip frames with no change. Checked
    pixel for pixel headlessly and on the emulator. On the tablet
    (2026-12-08, latency probe, counter taps, kept frames against the
    `full-redraw` build, two rounds of 15) a tap's frame takes 10–11 ms of
    GPU against 12, and the tap reaches the screen no sooner (47/54 ms
    against 54/49): a lone frame's GPU time there is mostly fixed. Drawing
    nothing at all (`paint-skip` every kind) still takes 9–13 ms, and
    vello_gpu's `bench_frame_after_a_rest` (AnyRender fork) shows why: on
    the Mali-G71 a frame waited for alone comes back in 13–15 ms whatever it
    draws, a plain clear pass too, at full or quarter size, while ten queued
    take 3–4 ms a frame. An isolated job pays ~10 ms (the driver powering
    the shader cores down between jobs, which no app setting changes;
    warming the GPU with jobs before the frame did not help). Damage still
    counts where frames follow each other (scrolling, animations);
  - ◐ a scroll moves the last frame's pixels and paints only the strip it
    uncovers (`scroll_shift.rs`, `WindowRenderer::shift_kept`). On the
    tablet (2026-12-08, release build) the long list scrolls at 58.3–59.3
    fps with 1–3% missed, from 47–56 and 7–22%; GPU 5.3 ms a frame from
    12.8. It took: dioxus-native forwarding `shift_kept`; damage drawn into
    small patches copied into the kept frame (a pass over the whole target
    loads and stores all of it on this GPU); a shown scrollbar no longer
    damaging its whole strip each frame; paint snapping a scroll
    container's clip to whole device pixels (f32 noise had a column down
    each edge repainted); and a fix for what is drawn over a scroller
    (a header's shadow) being dragged along by the move; and the move
    copying the region once, into a spare texture that then takes the
    kept frame's place (5.4 → 2.7 ms); and a touch's press shown only after
    the tap timeout (as Chrome), so a swipe no longer restyles and repaints
    the row it started on (flings 59.7–60.1 fps, 0–1% missed). Left: a
    swipe's first frame, built at the CPU's idle clock (with the clock held
    up, 59.0–60.0 fps). Numbers in g3-ui's `docs/native-performance.md`;
  - ☐ glyphs: 880 a frame cost 2.7ms even from the atlas;
  - ☐ a renderer that suits old mobile GPUs better: classic Vello loses the
    device there, Skia does not build for armv7 Android here.
- ☐ Incremental rounding when only part of the tree was laid out again, and
  the first frame of an animation (9 to 12ms of engine work on the tablet).
- ☑ Android: the g3-ui gallery builds with `dx build --android --renderer
  native`, and runs on a Galaxy Tab A. Left: safe-area insets (it draws
  under the status bar), system Back, and why the first launch after an
  install does not come to the front (not seen on the Android 15 emulator,
  2026-12-07: g3-stack's first launch after an install is resumed and
  focused; check on the Tab A's Android 11).
- ☑ The gallery runs on Dioxus Native: g3-ui branch `native-blitz`, crate
  `native/` (a window, a headless renderer, behaviour tests). No change to
  the library was needed for first paint or for the Rust-handled behaviour
  (segments, checkboxes, toggles, accordions, tabs, typing).
- ◐ Component gallery parity against Chrome (first paint, no script): 100
  pages (50 components, iOS and Material) at 390x844. On 2026-12-06: at 1x 93
  match (under 0.5% of cells differ), 5 close, 2 off, mean 0.2%; at 2x 74
  match, 24 close, 2 off, mean 0.4%, and 87 match, 11 close, 2 off, mean 0.3%
  once layout was rounded to device pixels. It started at mean 2.2% with 30
  matching.
  The picker wheel's tilt now matches (diff 2.85% to 0.99%). On 2026-12-07,
  after table widths and SVG client rects: at 2x 87 match, 11 close, 2 off,
  mean 0.2%, and the per-element size list shrank from 13 kinds (SVG shapes
  at 0x0, the table 421 vs 342) to 5: the refresher spinner (24.5 vs 20)
  and the spinner (62 vs 60) are mid-turn in Chrome's screenshot (they spin;
  Blitz renders time 0), so not engine bugs; a textarea (89.2 vs 88.2,
  `line-height: normal`), a stack (150 vs 149) and a span (14 vs 15) are.
  Left: those three, and states after interaction.
- ◐ Replace each `document::eval` (23 call sites) with a renderer-neutral Rust
  implementation, keeping JS only where the browser needs it. All 18 of g3-ui's
  scripts are handled under `native` (see W3); app crates are next.

### W4 — g3-route-transitions on native
- ◐ Page transitions under `native` run on the engine's View Transitions
  (W2), with the web stylesheet. Material forward measured on the emulator
  (screenrecord at 30 fps): the old page fades out drifting left, the new one
  fades in from the right and settles, over about 230ms, as the shared-axis
  keyframes say. Next: the same scene in the web playground to compare each
  motion (both platforms, push, sheet, segment) with Chrome frame by frame.

### W5 — Swift Circuits on native
- ☑ `native-blitz` branch; the app starts on Dioxus Native on Windows
  (`--no-default-features --features native`; the window runs with no
  errors). The stylesheets are inlined, the frame waits are frame-length
  sleeps, and saved progress loads.
- ☑ Headless check: `--features native-render` adds `swift-circuits
  render-native <dir> [--click sel] [--drag x1,y1,x2,y2]`, the real App
  painted on the CPU after each step. Home, the play screen and a drawn wire
  render as in the web view.
- ☑ Board gesture in Rust (pointer handlers on the board frame, through the
  viewBox, pressing near a pin snaps to it, as `board_gesture.js` does),
  with tests; web builds keep the script.
- ◐ Board: it renders through Blitz's SVG. Timed on the Windows box
  (`render-native … --tap 56,658 --frames 180`, a powered wire with current
  flowing, opt-level 1): every frame moved; update 0.45/0.62/1.12 ms and
  scene build 0.51/0.72/0.78 ms (median/p95/worst), none over 16.7 ms. The
  wgpu canvas (`swift-circuits/spikes/native-board`) waits on the same
  numbers from the Tab A's CPU and its GPU present times (W6); move to it
  only if SVG misses the budget there.
- ☑ Music through rodio under `native` (the settings drive a looping
  player; the shipped track is Opus, which rodio cannot decode, so native
  bundles a Vorbis copy), and the live session's minute refresh as a
  timer. Account download, deletion receipts and brand storage take the
  game's existing desktop paths, which use no script.
- ☑ Music pauses while the window is hidden: dioxus-native's new
  `use_page_visible()` (minimized, as Windows reports a zero-sized surface;
  occluded where winit reports it; suspended or without surfaces), the
  counterpart of `document.visibilityState`.
- ◐ Sign-in on Windows: the account screen renders, the email and password
  fields take typing (`render-native … --click 'input[type=email]' --type
  …`), the session cookie goes to the OS keyring (g3-auth's `mobile` and
  `desktop` both mean keyring), and a native window now takes its server
  from `SERVER_URL` as a phone does. Not yet run against a local server
  (the game's compose DB needs a port other than 8000, which another
  project holds).
- ◐ Google and Apple on desktop native (g3-auth `native-blitz`, 2026-12-07):
  both buttons now sign in in the system browser and come back to a
  one-request listener on `127.0.0.1` (RFC 8252).
  - Google (`google-desktop`): a **Desktop app** OAuth client, PKCE and
    `state`, and the code exchanged in the app. The ID token goes to the
    phones' callback with the server's nonce, and the server accepts the
    desktop client (`GOOGLE_DESKTOP_CLIENT_ID`).
  - Apple (`apple-desktop`): Apple returns only to HTTPS, so this is
    Android's handoff. The app names its listener's port
    (`ApplePrepare::loopback_port`), the server redirects the browser there
    with the one-time code, and the app redeems the code with its secret.
  - Swift Circuits turns both on under `native`; its account screen on
    Windows native (`render-native --click .sc-account-banner`) now shows
    both buttons, enabled when built with the client ids.
  - Tested by unit tests of the listener, PKCE (RFC 7636's vector),
    `state` and code parsing, and the challenge's stored return. Not run
    end to end: that needs a Google Desktop client and Apple's Services ID
    on a reachable server, which the maintainer has to create.
  - Purchases have no desktop store, as before.
- Found on the way: a range input with no author styling drew nothing and
  laid out at 0×0 (the UA stylesheet lacked `appearance: auto` and a size);
  fixed, with paint tests in `range_input.rs`.

### W6 — Devices
- ◐ **Scrolling on a 120 Hz phone** (OnePlus 12 class, Android 16, 2026-12-09;
  the user: smoothness and responsiveness are critical, and the web view's
  scroll felt better). Measured with SurfaceFlinger's per-frame times and
  `log-times` (scroll step per frame):
  - ☑ The phone held a NativeActivity's window at 60 Hz (the web view's got
    120): the activity now prefers the display's fastest mode, and the
    surface asks for 120 Hz while it moves (`138ee8204`; the dx fork's copy
    of the activity, `ad6f9d192`). Swift Circuits' level list then presents
    at 121 fps like the web view.
  - ☑ But presenting at 120 was not moving at 120: a fling's steps went 83,
    166, 83 px (frames held for one refresh or two), because every frame
    repainted the whole window: what was painted beneath a scroller counted
    as over it. Fixed for an opaque scroller (`d16c2824c`): 40–50% of the
    window instead of 100%.
  - ◐ **Layers.** Swift Circuits' page is transparent over an animated theme
    backdrop, so its content cannot move over the last frame: the scroller's
    content needs a layer of its own (painted once, its new strip added,
    composited over the backdrop each frame), as a browser composites it.
    Design (2026-12-09): one scroller at a time, from its first scroll, when
    the result is exactly what one picture would show: the scroller is a
    positioned stacking context without rounded corners, nothing on the way
    up fades, filters, blends, masks or clips it to a shape, and nothing in
    it is fixed, blends or filters its backdrop. Paint is split where the
    scroller's content starts and ends (`PaintScene::begin_layer_content` /
    `end_layer_content`) into *beneath* (the window without the content),
    the *content*, and *after* (scrollbars, what is drawn over it). The GPU
    renderer keeps two textures, beneath (window-sized, drawn where it
    changed) and the content (port-sized, transparent; a scroll copies it
    across and paints the strip it uncovers), and each frame draws beneath,
    the content at the port inside the clips that were open around it, then
    after (`WindowRenderer::render_layered`). The document plans the three
    damages (`take_scroll_layer`).
    Built 2026-12-09 (anyrender `3353509`, behind `layers`, off): a GPU test
    matches five layered frames to the page drawn whole, and blitz-tests check
    the planning. On the phone Swift Circuits' fling then paints only the
    strip, but frames came 20–27 ms apart (about 14 before): composing the two
    textures with Vello's image fills costs 6 ms of GPU for a full port, and
    painting stayed 4–10 ms of CPU. Next: a plain textured pass to compose,
    and finding what the paint list still takes in (`painted_over` counts
    boxes with no recorded order as over the port).
  - ☐ The CPU side of a frame is 4–6 ms (`vello_gpu: cmd`) even for a small
    damage; a 120 Hz frame has 8.3 ms in all.
  - ☐ Release velocity from when moves are handled, not when they happened
    (winit drops Android's event times; the fit can be off by a quarter),
    which changes how far a fling goes.
  - ☐ Paint order: a `position: fixed` box with `z-index: auto` paints after
    later positioned siblings (lifted to the viewport and appended), where
    CSS paints them in tree order.
- ◐ Swift Circuits on Dioxus Native runs on the Android emulator
  (`G3_Native_TabA`, 2026-12-07): from `crates/game`, `RUSTUP_TOOLCHAIN=nightly
  dx build --platform android --target x86_64-linux-android
  --no-default-features --fullstack false --features native --renderer native`
  with a dx built from the Dioxus fork (it now writes a NativeActivity for
  the native renderer; delete `target/dx/<app>/<profile>/android` after a
  web-view build, whose wry Kotlin files linger there). The lessons and
  level 1 were played by touch (a tap flips a switch, one drag draws the
  wire through every cell), the result card shows three stars, and progress
  survives a restart (g3-native-plugins' storage, now that dioxus-native
  hands manganis the Activity). The finished circuit's current animation:
  60 fps, 0–1% of refreshes missed, p95 about 20 ms (`smoothness.mjs`, three
  runs; emulator, so not a speed number). The store reports itself
  unavailable there, as expected without Play billing. System Back: a level
  returns home with the reverse animation and home leaves the app, through
  `dioxus_native_dom::use_back_handler` (new: handlers see Android's Back,
  from the callback or as the Back key, before the page) used by
  g3-route-transitions' `native-back` under `native`. g3-ui's sheets take
  Back first and close (a behaviour test with the window's handlers, and the
  gallery's bottom sheet on the emulator). Only the overlay on top acts, as
  in the web view: a dialog over a sheet leaves Back to the app and the sheet
  stays (behaviour test `a_dialog_keeps_back_from_the_sheet_beneath`).
- ◐ Swift Circuits on real devices (2026-12-07), release builds from
  `crates/game` (`dx build --platform android --target <armv7 or aarch64>
  --release --no-default-features --fullstack false --features native
  --renderer native`, `SERVER_URL=https://swift-circuits.invalid` so no
  server is reached):
  - **OnePlus CPH2583** (Android 16, arm64, 4x): starts in 0.46 s; home,
    lessons, touch and system Back work; a lesson's current animation holds
    60 fps with no missed refresh (3 runs, p95 16.6 ms). The panel can do
    120 Hz but the app is given 60: asking for more (`Surface.setFrameRate`)
    is open.
  - **Galaxy Tab A** (Android 11, 32-bit, Mali-G71): starts with the web-view
    build's saved progress; level 3 was played and solved by touch (three
    wires through every cell, the result card and history note). Two bugs
    found and fixed: ★ ☆ → drew as boxes (fontique matched Android's
    fallback fonts only by `postScriptName`, which Android 11 does not
    write, and never used the unnamed symbol families; Parley fork
    `3dc71c5b`), and any `backdrop-filter` made every frame a full repaint
    (now only damage reaching its box and what its blur reads, `paint_damage.rs`).
  - **Tablet frame rate (16 fps at first).** `--features log-times`: style
    and layout 3–5 ms, Blitz paint 30 ms, the GPU 82 ms, every frame a full
    repaint. Bisecting with the new `paint-skip` switch (`timing.rs`):
    gradients were half the GPU time (the Circuit board background stacks
    five full-screen ones) and box shadows a quarter, all of it repainted
    because the background's pulses (`.sc-circuit-signals`, a dash moving
    along every trace) made the one damage rectangle the whole window. Fixed
    (Blitz, AnyRender `7ab1c21`):
    - Damage is up to eight rectangles, not their union, through blitz-dom,
      blitz-paint, the shell and AnyRender's `render_damaged` (vello_gpu
      clears just those).
    - A shape inside a native `<svg>` damages where it was painted and where
      it paints now, not its `<svg>`; a dashed stroke's ink is its dashes;
      SVG elements away from the damage are not painted at all.
    - A `backdrop-filter` is repainted whole only when the renderer draws
      them (`WindowRenderer::draws_backdrop_filters`: Skia).
    Now (thin-LTO diagnostic build, 3 runs each): home 52–53 fps (damage 4%
    of the window, GPU 13 ms), a lesson 47–52 fps (7%, GPU 17 ms), the solved
    Lights out board 25 fps (15%, GPU 28 ms). On the board the CPU is the
    limit: 111 strokes take 13 ms (wires drawn in layers and finely dashed;
    the hybrid renderer expands strokes on the CPU). Next: cheaper strokes.
    The OnePlus phone with the same build: home and a lesson still 60 fps
    with no missed refresh (2 runs each), now 4% of the window repainted and
    1.9 ms of GPU a frame.
    Strokes are now cut to the pieces that reach the damage (dashes, or runs
    of segments; `trimmed_stroke` in `render/svg.rs`): a lesson's strokes
    5.0 → 2.9 ms. The solved board stayed at 25 fps: a `simpleperf` profile
    (`--app`, cpu-clock) puts 37% of the app's CPU in
    `vello_common::strip::render`, 6% in `clip::intersect` and 4% sorting
    tiles; stroke expansion is under 1%. The board's damage really is the
    animated wires (each drawn as several stacked strokes, all redrawn under
    the moving current), and the hybrid renderer computes coverage for every
    edge tile of them. fearless_simd (Vello's SIMD layer) has NEON for
    `aarch64` only, so on the Tab A's 32-bit userspace this runs the scalar
    fallback; the arm64 phone does not have the problem. Options: NEON for
    32-bit ARM upstream in fearless_simd, culling tiles outside the clip in
    vello_common, or a retained layer for content under an animation.
    2026-12-08: the damage clip is now a rectangle when the damage is one
    (and rectangles close together are one), the fast path in vello_gpu.
    Swift Circuits still has several rectangles apart (the pulses): painting
    each on its own under a rectangle clip was tried and dropped, a lesson
    fell from 46–55 to 42–45 fps (GPU 17 → 19 ms, painting 10 → 13 ms) as
    what spans rectangles was painted in each.
- ◐ **Web view against native, same app, same screens** (2026-12-07). Swift
  Circuits built twice from `native-blitz` for the emulator (release,
  `SERVER_URL=https://swift-circuits.invalid`): `--features mobile` (the web
  view) and `--features native --renderer native`. One script,
  `swift-circuits/target/compare/measure.sh`, runs both through the same steps:
  three cold starts timed to the first screen with content, 10 s of CPU on the
  home screen and on a lesson (`/proc/<pid>/stat`), PSS, and `smoothness.mjs`
  on each (3 × 4 s). Emulator (`G3_Native_TabA`), so the CPU and frame numbers
  only compare the two with each other:

  | | Web view | Native |
  | --- | --- | --- |
  | First content after launch | 3.7–4.6 s | 2.4–2.6 s |
  | CPU, home idle (% of a core) | 58 app + 31 web renderer = 89 | 51 |
  | CPU, lesson | 77 + 31 = 108 | 55 |
  | Memory (PSS) | 111 MB app + 69 MB renderer = 180 MB | 103 MB |
  | Home animation | 47–49 fps, 24–27% of refreshes missed | 52–54 fps, 16–19% missed |
  | Lesson animation | 48–49 fps, 24–26% missed | 52–53 fps, 20–21% missed |
  | APK | 20.0 MB | 31.0 MB |

  Native starts faster, uses about half the CPU and 40% less memory, and drops
  fewer frames; its APK is 11 MB larger (the engine, and the Vorbis copy of the
  music). Both draw the same screens (`compare/side-by-side.png`).

  **Galaxy Tab A** (armv7 release builds, same script, 2026-12-07):

  | | Web view | Native |
  | --- | --- | --- |
  | CPU, home idle (% of a core) | 202 | 122 |
  | CPU, lesson | 144 | 109 |
  | Memory (PSS) | 142 MB app (+ renderer, not found by the script) | 118 MB |
  | Home animation | 56–57 fps, 5–6% missed | 55–58 fps, 4–8% missed |
  | Lesson animation | 54–55 fps, 9% missed | 49–54 fps, 10–18% missed |
  | APK | 18.1 MB | 28.0 MB |

  Native uses 40% less CPU at home and a quarter less in a lesson, and less
  memory; frame rates are alike, native a little behind in the lesson. Start
  times are not comparable here: `screencap` takes about a second on this
  tablet (warm starts read 1.1 s for both); SurfaceFlinger puts native's first
  frame at 1.73 s cold.
- ◐ **Response time: a tap to its answer on screen** (2026-12-07). In the web
  view a click handler is a round trip (touch → WebView → JS → message to Rust
  → handler → edits sent back → DOM → the browser's frame); on native it is
  one process (event → handler → Blitz's frame). `g3/tools/latency.mjs`
  measures it from outside: it injects the tap itself (`latency/Tap.java`,
  run with `app_process`, printing the injection time on CLOCK_MONOTONIC) and
  reads when SurfaceFlinger presented each frame after it, on a still screen.
  It refuses to tap when the app is not in front. `g3/latency-probe` is the
  screen: a counter button and a button that re-renders 300 rows, both Rust
  `onclick`s, no pressed styles, built as a web view (`mobile`) and native.
  Emulator, medians of 10 taps, from the release to the screen settling:

  | | Web view | Native |
  | --- | --- | --- |
  | Counter | 169 ms (first frame 140) | 50 ms |
  | 300 rows re-rendered | 166 ms (first frame 147) | 61 ms |

  The first native run also showed a frame on every press, with nothing
  changed: the selection anchor, focus and the caret clamp each damaged the
  window or the button (fixed, W2 paint damage); the counter went from 71 to
  50 ms. A native tap's time on the emulator, from the shell's own timestamps
  (`log-damage`): the release reaches the app in 1–15 ms, the redraw starts
  0.5–16 ms later, the render takes 8–32 ms and waiting for a swapchain image
  4–15 ms (the emulator's GPU), and the compositor shows it 21–31 ms after
  submission; the handler itself is under a millisecond.

  **Galaxy Tab A** (armv7 release builds, same probe, medians of 10):

  | | Web view | Native |
  | --- | --- | --- |
  | Counter | 98 ms | 49 ms |
  | 300 rows re-rendered | 189 ms | 122 ms |

  After the text and hit-testing work of 2026-12-08 (same probe, release
  build, medians of 15): native counter 47 ms (40–53), 300 rows 103 ms
  (97–115, from 122).

  The 300 rows natively, from the shell's timestamps: the release reaches the
  app in 2–3 ms; the handler, Dioxus's diff and the DOM edits take about 5;
  the style pass 41 ms, of which 25 ms is deferred construction (building and
  shaping the 300 rows' text, about 80 µs each on this CPU) and 9 ms layout;
  the render 21–26 ms; and the GPU and the display 44–50 ms after submission.

  **Text construction** (2026-12-08, `bench_text_construct`: a style pass in
  which 300 rows of text all change). The app's 25 ms against the
  benchmark's 12 ms is the CPU clock, not the app: the Tab A's big cores idle
  at 936 MHz and the governor does not raise them to 1768 MHz within one
  pass, so after a rest (`BENCH_IDLE_MS=500`) every phase takes twice as
  long; a busy loop on another big core keeps the clock up and the pass back
  at 18 ms. Taps injected through the input manager skip Samsung's kernel
  touch booster (`/sys/class/input_booster`), which a real finger triggers,
  so the probe's native numbers may be pessimistic for a person's tap
  (unverified: needs a finger on the unlocked tablet). Fixed: box
  construction dropped every inline root's text layout and built a new one,
  so each changed row reallocated its buffers; it is rebuilt in place now,
  2.10 → 1.37 ms on the Windows box, 18.3 → 14.8 ms on the tablet (32.5 →
  27.2 ms after a rest). Tried and dropped: skipping parley's per-character
  font query when the first font covers the character (exact, but no
  measurable change on the tablet). What is left is spread out: harfrust
  shaping, ICU segmentation and analysis, line breaking, allocation.

  Rows whose text did not change are already left alone (`bench_text_*`,
  Windows, 300 rows): one row of new text 0.08 ms, a row added above them
  0.11, the last moved to the top 0.15, a new colour for all 0.15 (colour is
  read at paint; the brush is a node id), new padding around them 0.33; the
  same text set again damages nothing. The probe's tap changes every row's
  text, so all 300 need shaping. And at its ~18 characters a row, about 3.4 µs
  of the 4.4 µs per row is fixed cost, ~52 ns per character more
  (`BENCH_ROW_WORDS`), so reshaping only a changed word would save little. On
  the tablet the remaining fixed cost is spread out: fontique's query set up
  again for each row (~9%), memcpy of large structs (~11%, partly parley's
  line breaker building a `Reshaper` and its state per call), harfrust,
  analysis. Fixed: fontique now keeps a query's family lookups, matched fonts
  and fallback list for the next query while nothing in the collection
  changes (Parley fork), 13.8 → 11.9 ms on the tablet (text building 9.3 →
  7.5 ms); the WPT text slice and css-fonts (579 tests) are unchanged.
  Left:
  - ☐ text construction's remaining fixed cost per row (parley's line
    breaker builds a `Reshaper` and its state per call; harfrust plan and
    buffer setup); 300 rows of new text cost 12 ms warm;
  - ◐ hit testing: profiling the probe's process over ten counter taps
    (`simpleperf --app`, 2026-12-08) put 17% of its CPU in `hit_inner`: a
    tap runs 10 or 11 hit tests at the same point (6 or 7 on the press:
    hover, the IME's two and its text position, the event's target; 4 on
    the release), and each tested all 300 rows before the button. A box is
    now rejected from its geometry before any style is read: 48 → 37 µs a
    hit test on a big core, 136 → 84 µs on a little one. Left: run one hit
    test per pointer event rather than 6 or 7 (they share the point, and
    nothing a hit reads changes between them);
  - ☐ a real finger's tap timed on the tablet, to see the touch booster's
    effect (screen recording or the app's own `log-damage` timestamps);
  - ☑ whether the redraw waits for a frame callback after input: it does
    not (2026-12-08, tablet, `log-times` probe, 10 taps each). winit's
    Android loop handles the input, the shell's `Poll` and
    `RedrawRequested` in one iteration; from the release to the redraw is a
    steady 3.8 ms for the counter and 4.9 ms for the 300 rows (a frame
    callback would scatter it over 0–16 ms). That time is the probe's own:
    a tap re-renders its whole App, so Dioxus diffs all 300 rows. Of a
    counter tap's ~50 ms, the style pass is 4–5 ms (2.3–3.3 ms of it laying
    out the 300 cached rows again), the CPU render ~9 ms, and the rest is
    the GPU and the display (`gpu:` 13 to 47 ms for a 1200×272 damage);
  - ◐ the apps' own screens, natively on the tablet (2026-12-08, g3-ui
    gallery, md mode, `latency.mjs`): a toggle shows its pressed state 33
    ms after the touch and its switch moves at 60 frames a second (20
    frames over the 320 ms animation). Opening a bottom sheet showed its
    pressed state in 48 ms and its first frame 16 ms after the release, but
    drew the 1.1 s of the opening in 34 frames: the GPU took 24 ms a frame
    (37 at the 90th percentile) while the backdrop faded over 63% of the
    window. Painting only the damage clipped the scene to a path even for
    one rectangle, and vello_gpu turns every fill under a path clip into
    alpha strips; a rectangle now clips as a rectangle: 15 ms of GPU a frame
    (18 at the 90th percentile), scene painting 10 → 6.2 ms, 59 frames for
    the opening. Left: typing, the web view's numbers for the same screens,
    and a phone;
- ☐ iOS build (Mac session).
- ◐ Accessibility through AccessKit. **Android** (2026-12-07): the adapter runs on
  the NativeActivity, and with TalkBack on, the emulator's accessibility dump
  of Swift Circuits' home reads as a screen reader should: "PLAY", "DAILY 0 of 3
  today", "LEVELS 1 / 105 solved", "Mute music" (a toggle, unchecked), "Music
  volume" (a seek bar), the headings and the static text, each where it is on
  screen, nothing twice. Before, the tree had no text at all (text runs say
  nothing in AccessKit's model) and the adapter could not start on a
  NativeActivity. Clicks and focus from a screen reader go through
  `BaseDocument::click` and focus (tests); driving TalkBack itself over adb
  does not work on the emulator (its gestures and keyboard commands are not
  injected), so a person with TalkBack on a device is the remaining check.
  Swift Circuits hides its decorative chevrons (`aria-hidden`). Not done:
  explore-by-touch depends on hover events reaching the decor view (unverified),
  scroll actions, iOS (VoiceOver), and a pass over g3-ui's components.

### W7 — Every g3 and Gateway3 app
The goal is every app we ship running on Dioxus Native. Swift Circuits is the
pilot (W1). The rest, by owner, with what each needs beyond the template's
`native` feature (counts are source files with `rsx!` / with a script):

| App | Org | UI files / scripts | Extra work | State |
| --- | --- | --- | --- | --- |
| Swift Circuits | g3techhq | pilot | — | ☑ runs, measured (W1) |
| g3-stack (template) | g3techhq | — | the `native` feature itself | ◐ starts styled |
| donation-engine | g3techhq | — / 1 | export saved to Downloads; g3-charts | ◐ starts styled |
| big-dill | g3techhq | 16 / 1 | template copy; not in a git repository on this machine, so left unedited until it is | ☐ |
| ad-sentinel | g3techhq | 17 / 4 (+3 JS) | footage review: video (W2) | ☐ |
| skicut | g3techhq | 15 / 8 | video editing preview (W2) | ☐ |
| tally | g3techhq | 37 / 5 (+1 JS) | a desktop app (embedded SurrealDB, no server); branch `native-blitz` (2026-12-08): `native` beside the default `desktop`, the window maximized at the web view's sizes, stylesheets inlined, the close held by Dioxus Native's new close handler (hidden, books saved, then exit), the scripts' frame waits, register scroll and clipboard in `native_page.rs`. Starts styled on Windows at its books gate and exits cleanly on close. 2026-12-08: the number fields' filter as `onbeforeinput` and `onchange` handlers (`number_fields.rs`, unit-tested; not yet tried on screen) and the window icon sized per display through winit | ◐ starts styled |
| greenside-partee | g3techhq | 40 / 3 (+10 JS) | map / location through native plugins; branch `native-blitz` (2026-12-08): the template's `native` feature with the mobile build's plugins, the stylesheet inlined, account data and the deletion receipt saved to Downloads on a desktop. Against a local server (`adb reverse`) on the Tab A it plays a guest round end to end: sign-in, new game (its radios needed `change`, its steps a view transition torn down on time), the live scorecard and the course map, natively an SVG (below). The invite QR code, a web component script on the web, is natively an SVG path made with the `qrcode` crate. Everything its pages script now has a native path | ☑ plays a round |
| media-mancer | g3techhq | 77 / 5 | a media tracker with no player, so none of W2 (the row said media playback); branch `native-blitz` (2026-12-09, `afe73e8`): the template's `native` feature with the mobile build's paths, the stylesheet inlined, and its five scripts in `native_page.rs`: scroll memory per route for Content and the feed, the invite link through the clipboard plugin's share sheet, exports and the deletion receipt to Downloads on a desktop (shared as text on a phone; a .zip export has no way out on a phone yet), the import picker as the file input itself. The feed's swipe script (a slow drag moves one card) stays web-only: Blitz's scroll snap already moved one card a drag on the emulator. On the emulator against a local server: guest sign-in, Home, the Discover feed and its position kept across a tab switch. Found on the way: a `key` outside a list is ignored, so a keyed child under a route marker never remounted (now a list of one). Not checked: the tablet, sharing, the file input on Android (rfd has no Android dialog) | ◐ runs |
| keyscribe | g3techhq | 16 / 6 (+29 JS) | audio, the reader's text selection | ☐ |
| **tawny** | Gateway3B | 22 / 17 (+19 JS) | the video player (W2) and what rides on it (downloads, transport, the share timestamp), scroll memory and the video grid's script; branch `native-blitz`: `native` joins the desktop and mobile builds' native paths; its first screen found an engine bug (a `display: contents` element kept its layout children, fixed); the on-device backend is a separately built library the APK does not carry yet. Done 2026-12-08: mouse navigation (side buttons and the Back and Forward keys through the window, below), and `native_page.rs` for the small scripts: an `eval` answers nothing at once on native, so the connection's 20 s deadline fired before its request left; now tokio timers, a file per localStorage key (the remembered account, the cached library), the root's background and the content scroll through the document, the time zone from chrono, the export saved to Downloads (shared on Android); downloads hidden until the player can keep videos. On the Tab A it first crashed in g3-native-plugins' media plugin (Android 11 lacks `addOnWindowVisibilityChangeListener`; guarded on its main, 2026-12-08), and now starts styled at its setup screen. 2026-12-09: plays videos natively (DASH from the session's tracks, sound, pause, seek, progress, autoplay; tawny `f597c2a`); the way there found two engine panics on removed nodes (a view transition's captured element, a removed form control), fixed. Captions too (WebVTT drawn by the app, tawny `50dbb8d`). Speed (tawny `8e54879`) and quality choice (`b5676dc`: the manifest holds the chosen height alone and the new source carries on from the old one's position) too. Scroll memory too (tawny `f20efcf`: each page's offset put back on returning; the web view also holds the top card while a list changes). Not yet on native: picture-in-picture. Tried 2026-12-09: the plugin pins the activity, but the window then stays frozen at full size, because winit-android 0.31.0-beta.4 sends neither redraws nor resizes while the activity is paused (Android pauses it in PiP; its own TODO points at winit PR 3897). Needs a winit fork gating on Start/Stop instead of Resume/Pause (a patch in Blitz alone would not reach the apps); tawny's side is ready as `g3/out/tawny-pip-wip.patch` (local) | ◐ plays video |
| wealth-wedges | Gateway3B | 20 / 1 | sideload only, kept off g3tech infrastructure; branch `native-blitz`: the template's `native` feature, the updater on dioxus-timers. 2026-12-08: `server_url` set the server only for `mobile`, so the native build stopped at "Can't reach the server"; with that fixed, on the Tab A against a local server and its Schwab simulator: guest sign-in, Accounts, a pie built (a nested group added and removed) and saved, Activity, and Settings (the iOS style, a select saved, toggles). Not checked: connecting Schwab (a browser sign-in) | ☑ runs |
| rill | none yet | 1 / 0 | Dioxus 0.7 and eq_ui, not g3-ui: move to the g3 stack first | ☐ |

Libraries the apps share, ported once: **g3-ui** ☑ (W3), **g3-charts** ◐
(stylesheet inlined), **g3-route-transitions** and **g3-auth** ◐ (branches
`native-blitz`; `use_mouse_history_buttons` takes the mouse's side buttons and
the Back and Forward keys from Dioxus Native's new Back and Forward handlers,
2026-12-08, where Blitz had turned the side buttons into the middle one), **g3-brand** ◐ (branch `native-blitz`: a `native` feature
re-checks the catalog and the updater every minute, where the web view's
script listens for the page coming back), **g3-cache** and
**g3-native-plugins** ☐ (g3-cache's IndexedDB events script; on Android it
already reads redb). g3-payments has no UI.

Not Dioxus, so out of this initiative unless rewritten: accretis (Angular and
Ionic), UltimateCharades (Angular 9), lol-draft (Leptos), the Bevy games
(crab_game, heroes-of-azaria, marble-fight, wingsworn: they draw their own
frames), bots (NestJS), Email (Go), gateway3-site and the g3tech site (Astro).

Order: the apps with fewest scripts and no media first (big-dill, wealth-wedges,
tally), then
the ones whose media work W2 shares (tawny, media-mancer, skicut,
ad-sentinel, keyscribe), tawny first among those as the largest Gateway3 app.

- ☑ Tailwind v4 needs: `@property` (its `--tw-*` initial values; without it
  shadows, rings and transforms computed to nothing), `system-ui`, and
  `color-mix()`; enabled in Blitz 2026-12-07 (W2). Its reset's selector list
  (`::backdrop`, `::file-selector-button`) parses in Servo mode.
- ◐ **g3-stack**, the template the apps are made from (branch
  `native-blitz`, 2026-12-07): a `native` feature as in Swift Circuits (Blitz
  launch, Android `android_main`, the stylesheet inlined, the updater polled
  with `dioxus-timers` instead of a page interval). It builds for the
  emulator and starts styled, at its "Can't reach the server" screen (built
  with an unreachable `SERVER_URL`). Not yet: the server build on this
  machine (rustc crashes on `surrealdb-core` while the emulator holds the
  memory), so sign-in and the notes feature are unchecked natively.
- ◐ **donation-engine** (branch `native-blitz`, 2026-12-07): the template's
  `native` feature, and its one script (a Blob download of an export) saved
  to the Downloads folder on a native desktop instead (Android shares it
  through the native plugins, as before). Starts styled on the emulator, at
  "Can't reach the server". Needed **g3-charts** `native` (branch
  `native-blitz`): its stylesheet inlined, as native loads no asset links.
- ☑ **`submit`** in Blitz (2026-12-09, `3a3159f06`): a form a person submits (Enter in its only field, or a submit button) fires `submit` at it, bubbling and cancelable, with its entry list (Dioxus's FormData values); going to the action is the default action. Before, Blitz navigated at once and an `onsubmit` never ran, so g3-ui's `Searchbar` did nothing on Enter in every app (found in tawny's online search). Tests `form_submit`. The same day: a form control added and removed in one batch panicked when the batch set form owners (`d4c97c046`).
- ☑ **`beforeinput`** in Blitz (2026-12-08): dispatched, cancelable and bubbling, before a text field applies an edit: a key's text (`insertText`), Backspace and Delete (`deleteContent*`, `deleteWord*` with the action key), Enter in a textarea (`insertLineBreak`), a cut (`deleteByCut`), a paste once the clipboard's text arrives (`insertFromPaste`) and an IME's commit (`insertText`; refused, the composition ends with nothing inserted). The event driver dispatches it between the key or IME event's handlers and its default action, which a prevented `beforeinput` skips. Dioxus Native hands it to `onbeforeinput` as `BeforeInputData`. Tests: `tests/blitz-tests/tests/before_input.rs` (a handler on the driver, and a Dioxus `onbeforeinput` refusing what is not a digit). Not yet: macOS's Backspace and other edits that arrive as Apple key bindings, undo/redo (Blitz has neither).
- ☑ **greenside-partee's course map** is Leaflet on the web; natively (2026-12-08, `course_map_native.rs`) it is an inline SVG Blitz paints: the course has no tiles, only its own OpenStreetMap features, so no tile layer is needed. One `<g>` in meters, so a drag moves a single transform; strokes and dots kept their pixel size by dividing by the zoom; labels as HTML over it. Fit to the hole, drag, wheel and pinch zoom, a tap to measure. Checked on the Tab A: fit, tap, drag and the next hole; pinch is untested there (`adb` injects one finger).
- ☐ The rest: carry the template's `native` feature over, replace the
  scripts, check the screens against the web view. All of them need a
  reachable server to get past their first screen, which on this machine
  means building the server while the emulator is not running (rustc runs
  out of memory on `surrealdb-core` otherwise).

## Parity: how we find engine bugs

```sh
# In g3-ui (branch native-blitz): one HTML page per component and mode.
cargo run --example ssr_gallery --features playground -- target/gallery
# Here: render them in Chrome and in Blitz, compare pixels and element boxes.
cargo +1.99.1 build --release --example g3_render
node g3/tools/parity.mjs ../g3-ui/target/gallery --out ../g3-ui/target/parity --scale 1 --sheets
```

The report ends with the innermost elements whose size differs from Chrome's,
grouped by how often: each line is one engine bug or one browser default, and
fixing the top line usually clears many pages. Reduce it to a small page,
compare that page the same way, fix the engine, add a `tests/blitz-tests`
case. Use `--scale 1` for box work (see the `line-height: normal` item in W2)
and the default 2x for a look at device-like rendering. Chrome uses Arial for
form controls on Windows where Blitz uses the system font, so a button that
does not set its font differs in text width there; that is the platform, not
a bug.

## Working notes

- Pointer timing, flings, smooth scrolls and visibility reports read
  `BaseDocument::clock_ms`, which a test can set (`set_clock_ms`): the
  scroll snap and fragment navigation tests run on their own time now, not
  the machine's (they had failed on a busy machine).

- Local builds pick up `Projects/.cargo/config.toml`: it patches the Dioxus
  crates to the sibling `Projects/dioxus` fork and sets `jobs = 2`. Don't
  commit a `Cargo.lock` that resolves to local paths. To re-lock, move that
  file aside, restore `Cargo.lock` from git and run `cargo metadata`.
- Apps and libraries depend on this fork by git (`branch = "g3"`); the same
  config file points that URL at this checkout for local builds.
- An app turns the native renderer on with a cargo feature named `native`
  that enables this fork's `dioxus-native`, and calls `dioxus_native::launch`
  under it. The name matters: `dx --renderer native` uses a feature called
  `native` if the crate has one, and otherwise enables `dioxus/native`, which
  is Dioxus's own copy built on Blitz from crates.io and cannot be in the same
  build as this fork (two Stylos).
- Toolchain: Blitz needs Rust 1.96+; use `cargo +1.99.1` on the Windows box.
- Headless rendering: `cargo run --release --example screenshot <file-or-url>`.
