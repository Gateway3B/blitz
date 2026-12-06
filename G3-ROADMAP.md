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
- ☐ Builds and renders on Windows (GPU and CPU renderers).
- ☐ Parity harness: render the same HTML/CSS in Blitz and in Chrome, diff the
  images, keep a gallery of g3-ui components as the regression suite.
- ☐ WPT checkout at `wpt/WPT_COMMIT` for engine work.
- ☐ Carry the still-relevant patches from the October `blitz-exp` experiment
  (hit testing in border-box coordinates, transforms in
  `getBoundingClientRect`, Shift+wheel, Android night mode, rustls roots).

### W1 — Carry upstream PRs for audited gaps
| Gap (uses in g3 code) | Upstream PR(s) | Status |
| --- | --- | --- |
| CSS `fill`/`stroke`/… on inline SVG (~400) | #1320, #1267; native SVG stack #1551–#1555 | ☐ |
| `text-overflow` (37) | #893, #1015 | ☐ |
| `position: sticky` (16) | #887, #960 | ☐ |
| `-webkit-line-clamp` (14) | #756 | ☐ |
| Password inputs (13) | #482, #1519 | ☐ |
| `<select>` (2) | #1321 | ☐ |
| IME composition | #1086, #1513, #844 | ☐ |
| Android: safe-area insets, fling, soft keyboard, accessibility | #370, #1646, #1272, #1633, #1539 | ☐ |
| Frame pacing to display refresh | #1311 | ☐ |

### W2 — Original engine work (nothing upstream yet)
- ◐ **Container queries** (`@container`, `container-type`, `cq*` units; 82
  rules, the g3-ui app shell depends on them). Working on
  `g3-own/container-queries`: all 32 rows of `g3/probes/container-queries.html`
  pass (as in Chrome). Needed a Stylo patch, because Stylo only parsed
  `@container` and `cq*` for Gecko. Left: size containment of the container's
  intrinsic size (Taffy has no `contain: size`), WPT numbers, publishing the
  Stylo fork.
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
- ☐ Component gallery parity against Chrome, component by component.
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

## Working notes

- Local builds pick up `Projects/.cargo/config.toml`: it patches the Dioxus
  crates to the sibling `Projects/dioxus` fork and sets `jobs = 2`. Don't
  commit a `Cargo.lock` that resolves to local paths.
- Toolchain: Blitz needs Rust 1.96+; use `cargo +1.99.1` on the Windows box.
- Headless rendering: `cargo run --release --example screenshot <file-or-url>`.
