//! Where a frame's paint time goes, by kind of drawing command (feature
//! `paint-times`).
//!
//! The renderer does the expensive part of drawing inside the calls Blitz
//! makes on it: Vello's hybrid renderer turns every path into coverage strips
//! as it is filled. Timing each call, grouped by kind, attributes that work to
//! the CSS that asked for it on a device where a profiler cannot unwind the
//! stack. One line per frame:
//!
//! ```text
//! paint 14.8ms: fill-rect 38/0.4 fill-path 21/3.1 stroke 15/1.2 glyphs 91(812)/6.0 ...
//! ```
//!
//! is `count/milliseconds` per kind (glyph runs, with the glyphs in brackets).
//!
//! To find what a frame costs the GPU, kinds of drawing can be left out while the app runs:
//! list them, separated by spaces or lines, in `$BLITZ_PAINT_SKIP` or, on Android (where an
//! app has no environment to set), in `/data/data/<package>/files/paint-skip` (write it
//! with `adb shell run-as <package>` on a debuggable build). The file is read every frame.
//! Kinds: `fill-rect`, `fill-rounded`, `fill-path`, `gradient` (any fill or stroke with a
//! gradient), `image`, `stroke`, `glyphs`, `shadow`, `clip` (clip layers are not pushed),
//! `layer` (layers are pushed as a plain clip: no opacity, blend, filter or isolation),
//! and `textures` (no scene is rendered to a texture: view-transition images are painted
//! again each frame, as before they had textures).

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyrender::{
    BoxShadowKind, Filter, Glyph, MaskMode, NonUniformRoundedRect, NormalizedCoord, PaintRef,
    PaintScene, RegisterResourceError, RenderContext, ResourceId,
};
use kurbo::{Affine, Shape, Stroke, Vec2};
use peniko::{BlendMode, Color, Fill, FontData, StyleRef};

#[derive(Default, Clone, Copy)]
struct Tally {
    count: u32,
    time: Duration,
}

/// The kinds of drawing to leave out this frame.
#[derive(Default)]
struct Skips {
    fill_rect: bool,
    fill_rounded: bool,
    fill_path: bool,
    gradient: bool,
    image: bool,
    stroke: bool,
    glyphs: bool,
    shadow: bool,
    clip: bool,
    layer: bool,
    textures: bool,
}

impl Skips {
    fn read() -> Self {
        let list = std::env::var("BLITZ_PAINT_SKIP").ok().or_else(|| {
            // An Android app's command line is its package name.
            let package = std::fs::read_to_string("/proc/self/cmdline").ok()?;
            let package = package.trim_end_matches('\0');
            std::fs::read_to_string(format!("/data/data/{package}/files/paint-skip")).ok()
        });
        let mut skips = Self::default();
        for kind in list.iter().flat_map(|list| list.split_whitespace()) {
            match kind {
                "fill-rect" => skips.fill_rect = true,
                "fill-rounded" => skips.fill_rounded = true,
                "fill-path" => skips.fill_path = true,
                "gradient" => skips.gradient = true,
                "image" => skips.image = true,
                "stroke" => skips.stroke = true,
                "glyphs" => skips.glyphs = true,
                "shadow" => skips.shadow = true,
                "clip" => skips.clip = true,
                "layer" => skips.layer = true,
                "textures" => skips.textures = true,
                _ => {}
            }
        }
        skips
    }

    fn brush(&self, brush: &PaintRef<'_>) -> bool {
        match brush {
            anyrender::Paint::Gradient(_) => self.gradient,
            anyrender::Paint::Image(_) | anyrender::Paint::Resource(_) => self.image,
            _ => false,
        }
    }

    fn any(&self) -> bool {
        self.fill_rect
            || self.fill_rounded
            || self.fill_path
            || self.gradient
            || self.image
            || self.stroke
            || self.glyphs
            || self.shadow
            || self.clip
            || self.layer
            || self.textures
    }
}

#[derive(Default)]
struct Tallies {
    fill_rect: Tally,
    fill_rounded: Tally,
    fill_path: Tally,
    stroke: Tally,
    glyphs: Tally,
    glyph_count: u32,
    clip_rect: Tally,
    clip_path: Tally,
    layer: Tally,
    pop: Tally,
    shadow: Tally,
}

/// A [`PaintScene`] that passes every call on to `inner` and times it.
pub(crate) struct TimedScene<'s, S: PaintScene> {
    inner: &'s mut S,
    tallies: Tallies,
    started: Instant,
    skips: Skips,
    /// For each layer pushed and not yet popped, whether it was left out.
    skipped_layers: Vec<bool>,
}

impl<'s, S: PaintScene> TimedScene<'s, S> {
    pub(crate) fn new(inner: &'s mut S) -> Self {
        Self {
            inner,
            tallies: Tallies::default(),
            started: Instant::now(),
            skips: Skips::read(),
            skipped_layers: Vec::new(),
        }
    }

    /// Prints the frame's line.
    pub(crate) fn report(self) {
        let total = self.started.elapsed();
        let t = &self.tallies;
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let item =
            |name: &str, tally: Tally| format!("{name} {}/{:.1}", tally.count, ms(tally.time));
        if self.skips.any() {
            println!("paint: skipping some kinds of drawing (paint-skip)");
        }
        println!(
            "paint {:.1}ms: {} {} {} {} glyphs {}({})/{:.1} {} {} {} {} {}",
            ms(total),
            item("fill-rect", t.fill_rect),
            item("fill-rounded", t.fill_rounded),
            item("fill-path", t.fill_path),
            item("stroke", t.stroke),
            t.glyphs.count,
            t.glyph_count,
            ms(t.glyphs.time),
            item("clip-rect", t.clip_rect),
            item("clip-path", t.clip_path),
            item("layer", t.layer),
            item("pop", t.pop),
            item("shadow", t.shadow),
        );
    }
}

fn timed<R>(tally: &mut Tally, f: impl FnOnce() -> R) -> R {
    let start = Instant::now();
    let result = f();
    tally.count += 1;
    tally.time += start.elapsed();
    result
}

/// Whether a shape that is not a plain rect is a rounded rectangle (a CSS
/// box with a radius), which renderers draw as a path.
fn is_rounded(shape: &impl Shape) -> bool {
    shape.as_rounded_rect().is_some()
        || std::any::type_name_of_val(shape).ends_with("NonUniformRoundedRect")
}

impl<S: PaintScene> RenderContext for TimedScene<'_, S> {
    fn try_register_custom_resource(
        &mut self,
        resource: Box<dyn std::any::Any>,
    ) -> Result<ResourceId, RegisterResourceError> {
        self.inner.try_register_custom_resource(resource)
    }

    fn unregister_resource(&mut self, resource_id: ResourceId) {
        self.inner.unregister_resource(resource_id)
    }

    fn renderer_specific_context(&self) -> Option<Box<dyn std::any::Any>> {
        self.inner.renderer_specific_context()
    }

    fn render_to_resource(
        &mut self,
        scene: &anyrender::recording::Scene,
        width: u32,
        height: u32,
    ) -> Option<ResourceId> {
        if self.skips.textures {
            return None;
        }
        self.inner.render_to_resource(scene, width, height)
    }
}

impl<S: PaintScene> PaintScene for TimedScene<'_, S> {
    fn reset(&mut self) {
        self.inner.reset()
    }

    fn push_layer(
        &mut self,
        fill: Fill,
        blend: impl Into<BlendMode>,
        alpha: f32,
        transform: Affine,
        clip: &impl Shape,
        filter: Option<Arc<Filter>>,
        backdrop_filter: Option<Arc<Filter>>,
    ) {
        let inner = &mut *self.inner;
        if self.skips.layer {
            self.skipped_layers.push(false);
            timed(&mut self.tallies.layer, || {
                inner.push_clip_layer(fill, transform, clip)
            });
            return;
        }
        self.skipped_layers.push(false);
        timed(&mut self.tallies.layer, || {
            inner.push_layer(fill, blend, alpha, transform, clip, filter, backdrop_filter)
        })
    }

    fn push_clip_layer(&mut self, fill: Fill, transform: Affine, clip: &impl Shape) {
        self.skipped_layers.push(self.skips.clip);
        if self.skips.clip {
            return;
        }
        let tally = if clip.as_rect().is_some() {
            &mut self.tallies.clip_rect
        } else {
            &mut self.tallies.clip_path
        };
        let inner = &mut *self.inner;
        timed(tally, || inner.push_clip_layer(fill, transform, clip))
    }

    fn push_mask_layer(
        &mut self,
        fill: Fill,
        mode: MaskMode,
        transform: Affine,
        clip: &impl Shape,
    ) {
        self.skipped_layers.push(false);
        let inner = &mut *self.inner;
        timed(&mut self.tallies.layer, || {
            inner.push_mask_layer(fill, mode, transform, clip)
        })
    }

    fn begin_layer_content(&mut self) {
        self.inner.begin_layer_content()
    }

    fn end_layer_content(&mut self) {
        self.inner.end_layer_content()
    }

    fn pop_layer(&mut self) {
        if self.skipped_layers.pop() == Some(true) {
            return;
        }
        let inner = &mut *self.inner;
        timed(&mut self.tallies.pop, || inner.pop_layer())
    }

    fn stroke<'a>(
        &mut self,
        style: &Stroke,
        transform: Affine,
        brush: impl Into<PaintRef<'a>>,
        brush_transform: Option<Affine>,
        shape: &impl Shape,
        anti_aliasing: anyrender::AntiAliasing,
    ) {
        let brush = brush.into();
        if self.skips.stroke || self.skips.brush(&brush) {
            return;
        }
        let inner = &mut *self.inner;
        timed(&mut self.tallies.stroke, || {
            inner.stroke(
                style,
                transform,
                brush,
                brush_transform,
                shape,
                anti_aliasing,
            )
        })
    }

    fn fill<'a>(
        &mut self,
        style: Fill,
        transform: Affine,
        brush: impl Into<PaintRef<'a>>,
        brush_transform: Option<Affine>,
        shape: &impl Shape,
        anti_aliasing: anyrender::AntiAliasing,
    ) {
        let brush = brush.into();
        let (tally, skip) = if shape.as_rect().is_some() {
            (&mut self.tallies.fill_rect, self.skips.fill_rect)
        } else if is_rounded(shape) {
            (&mut self.tallies.fill_rounded, self.skips.fill_rounded)
        } else {
            (&mut self.tallies.fill_path, self.skips.fill_path)
        };
        if skip || self.skips.brush(&brush) {
            return;
        }
        let inner = &mut *self.inner;
        timed(tally, || {
            inner.fill(
                style,
                transform,
                brush,
                brush_transform,
                shape,
                anti_aliasing,
            )
        })
    }

    fn draw_glyphs<'a, 's: 'a>(
        &'s mut self,
        font: &'a FontData,
        font_size: f32,
        hint: bool,
        normalized_coords: &'a [NormalizedCoord],
        embolden: Vec2,
        style: impl Into<StyleRef<'a>>,
        brush: impl Into<PaintRef<'a>>,
        brush_alpha: f32,
        transform: Affine,
        glyph_transform: Option<Affine>,
        glyphs: impl Iterator<Item = Glyph> + Clone,
        anti_aliasing: anyrender::AntiAliasing,
    ) {
        if self.skips.glyphs {
            return;
        }
        self.tallies.glyph_count += glyphs.clone().count() as u32;
        let inner = &mut *self.inner;
        timed(&mut self.tallies.glyphs, || {
            inner.draw_glyphs(
                font,
                font_size,
                hint,
                normalized_coords,
                embolden,
                style,
                brush,
                brush_alpha,
                transform,
                glyph_transform,
                glyphs,
                anti_aliasing,
            )
        })
    }

    fn draw_box_shadow(
        &mut self,
        transform: Affine,
        box_shape: &NonUniformRoundedRect,
        offset: Vec2,
        spread: f64,
        std_dev: f64,
        color: Color,
        kind: BoxShadowKind,
    ) {
        if self.skips.shadow {
            return;
        }
        let inner = &mut *self.inner;
        timed(&mut self.tallies.shadow, || {
            inner.draw_box_shadow(transform, box_shape, offset, spread, std_dev, color, kind)
        })
    }
}
