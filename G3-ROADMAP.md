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
- **Upstream first.** Before building a feature, search upstream PRs
  (`gh pr list --repo DioxusLabs/blitz --state all --search <feature>`). In
  December 2026 there were 418 open PRs, covering most of our gaps. Carry and
  test those rather than rewriting them. Write original code only where nothing
  exists, and shape it so it can go upstream as one PR per feature.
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
- **Respect upstream's AGENTS.md** (no AI co-author trailers in this repo, one
  feature per commit, fixes for Taffy/Parley/Stylo/anyrender go to those repos
  or are carried as explicit patches listed in G3-PATCHES.md).

## Workstreams

Status key: ☐ not started · ◐ in progress · ☑ done (with where the evidence is).

### W0 — Foundation
- ☑ Fork `DioxusLabs/blitz` to `Gateway3B/blitz`, `g3` branch, this file.
- ☑ Builds and renders on Windows with the CPU renderer (`g3_render`, the test
  suite: 616 tests pass on `g3`). ☐ GPU renderer in a window.
- ☑ Parity harness (see "Parity" below).
- ☐ WPT checkout at `wpt/WPT_COMMIT` for engine work.
- ☐ Carry the still-relevant patches from the October `blitz-exp` experiment
  (hit testing in border-box coordinates, Shift+wheel, Android night mode,
  rustls roots). Transforms in `getBoundingClientRect` is upstream #1798.
- ☐ A `Cargo.lock` on `g3` that matches the Stylo (and Taffy) patches, made
  without the local path overrides.

### W1 — Carry upstream PRs for audited gaps
| Gap (uses in g3 code) | Upstream PR(s) | Status |
| --- | --- | --- |
| CSS `fill`/`stroke`/… on inline SVG (~400) | native SVG stack #1541–#1555 | ☑ on `g3`; `svg-css` probe 26/26 |
| `:has()` (~170), `:nth-child(of)` | #1826, #800 | ☑ on `g3`; `selectors` probe 29/29 |
| `text-overflow` (37) | #1015 | ☑ on `g3` |
| Baselines of inline boxes in measured contexts | #1279 + taffy#1361 | ◐ `g3-carry/inline-baselines` |
| `position: sticky` (16) | #887, #960 | ◐ `g3-carry/text-layout` |
| `-webkit-line-clamp` (14) | #756 | ◐ `g3-carry/text-layout` |
| Password inputs (13) | (#482, #1519) | ☑ on `g3`, our own implementation |
| Input types, placeholders, `<select>` (2), `:required`, `:read-only`, `:placeholder-shown` | #1458, #1676, #1325, #1321 | ◐ `g3-carry/forms`; `forms` probe 15/28 before |
| Transforms in client rects | #1798 | ☐ |
| Margin, border and padding on non-atomic inlines | #1018 | ☐ |
| IME composition | #1086, #1513, #844 | ☐ |
| Android: safe-area insets, fling, soft keyboard, accessibility | #370, #1646, #1272, #1633, #1539 | ☐ |
| Frame pacing to display refresh | #1311 | ☐ |

### W2 — Original engine work (nothing upstream yet)
- ☑ **Container queries** (`@container`, `container-type`, named containers,
  `cq*` units; 82 rules, the g3-ui app shell depends on them). On `g3`;
  `container-queries` probe 32/32 as in Chrome. Needed a Stylo patch
  (`Gateway3B/stylo`). Left: size containment of the container's intrinsic
  size (Taffy has no `contain: size`), WPT numbers, upstream PRs.
- ☑ Browser defaults for form controls (border-box buttons, 13.33px system
  font) and baselines for inputs, checkboxes and radios. Found by parity.
- ☐ **`line-height: normal` at scale factors other than 1.** Parley rounds a
  font's ascent, descent and line gap to device pixels; Chrome and Safari
  round them to CSS pixels. At 1x the two agree exactly; at 2x a 12px Times
  line is 13.5px in Blitz and 15px in Chrome, so text-heavy pages drift by up
  to 1.5px a line. Needs a Parley change (quantise in layout units).
- ☐ Client rects for table rows (`tr` is 0x0) and for native SVG shapes.
- ☐ Default width of a text input (`size` attribute; 300px today, about 20
  characters in browsers) and of a textarea's rows with `line-height: normal`.
- ☐ `overflow: auto` (scrollbars only when content overflows).
- ☐ Scroll snap (`scroll-snap-type`/`-align`/`-stop`; carousels).
- ☐ Input types `email`/`url`/`tel`/`number`/`search` as text inputs with the
  right soft keyboard.
- ☐ `<audio>`/`<video>`: at least audio playback through a native backend.
- ☐ View Transitions, or an equivalent the engine can do (see W4).
- ☐ `paint-order`, `transform-box` (Swift Circuits labels and part animations).
- ☐ `env(safe-area-inset-*)` values on mobile.
- ☐ `backdrop-filter` and full `filter` on the default (non-Skia) renderer.

### W3 — g3-ui on native
- ☐ `native` feature; playground runs on Dioxus Native on Windows.
- ◐ Component gallery parity against Chrome (first paint, no script): g3-ui
  branch `native-blitz`, `examples/ssr_gallery.rs` writes 100 pages (50
  components, iOS and Material). On 2026-12-05 at 390x844, 1x: 79 pages match
  (under 0.5% of cells differ), 14 close, 7 off, mean 0.5%. Before the UA
  stylesheet, baseline and native SVG work it was mean 2.2% with 30 matching.
  Left: the baseline carry above (shelf, tabs, stepper), table header height,
  transformed elements, and states after interaction.
- ☐ Replace each `document::eval` (23 call sites) with a renderer-neutral Rust
  implementation, keeping JS only where the browser needs it.

### W4 — g3-route-transitions on native
- ☐ Page transitions without the View Transitions API under `native` (CSS
  animations on the outgoing and incoming page), or on View Transitions if W2
  lands them.

### W5 — Swift Circuits on native
- ☐ `native-blitz` branch; the app starts on Dioxus Native on Windows.
- ☐ Board as a wgpu canvas inside the page, reusing
  `swift-circuits/spikes/native-board` (WGSL renderer, already measured).
- ☐ Storage, audio, sign-in and purchases without `eval`.

### W6 — Devices
- ☐ Android build on the Galaxy Tab A (SM-T510, 32-bit, Mali-G71); measure
  against the WebView numbers in the spike doc (idle ~2.0 s CPU/10 s;
  animating ~20–27 s/10 s).
- ☐ iOS build (Mac session).
- ☐ Accessibility pass (TalkBack / VoiceOver) through AccessKit.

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

- Local builds pick up `Projects/.cargo/config.toml`: it patches the Dioxus
  crates to the sibling `Projects/dioxus` fork and sets `jobs = 2`. Don't
  commit a `Cargo.lock` that resolves to local paths.
- Toolchain: Blitz needs Rust 1.96+; use `cargo +1.99.1` on the Windows box.
- Headless rendering: `cargo run --release --example screenshot <file-or-url>`.
