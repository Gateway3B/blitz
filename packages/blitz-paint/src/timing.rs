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

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyrender::{
    BoxShadowKind, Filter, Glyph, MaskMode, NonUniformRoundedRect, NormalizedCoord, PaintRef,
    PaintScene, RegisterResourceError, RenderContext, ResourceId,
};
use kurbo::{Affine, Shape, Stroke, Vec2};
use peniko::{BlendMode, Color, Fill, FontData, StyleRef};

/// How many more non-rect fills to describe in the log (temporary).
static DESCRIBE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[derive(Default, Clone, Copy)]
struct Tally {
    count: u32,
    time: Duration,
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
}

impl<'s, S: PaintScene> TimedScene<'s, S> {
    pub(crate) fn new(inner: &'s mut S) -> Self {
        Self {
            inner,
            tallies: Tallies::default(),
            started: Instant::now(),
        }
    }

    /// Prints the frame's line.
    pub(crate) fn report(self) {
        let total = self.started.elapsed();
        let t = &self.tallies;
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let item =
            |name: &str, tally: Tally| format!("{name} {}/{:.1}", tally.count, ms(tally.time));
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
        timed(&mut self.tallies.layer, || {
            inner.push_layer(fill, blend, alpha, transform, clip, filter, backdrop_filter)
        })
    }

    fn push_clip_layer(&mut self, fill: Fill, transform: Affine, clip: &impl Shape) {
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
        let inner = &mut *self.inner;
        timed(&mut self.tallies.layer, || {
            inner.push_mask_layer(fill, mode, transform, clip)
        })
    }

    fn pop_layer(&mut self) {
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
        if DESCRIBE.load(std::sync::atomic::Ordering::Relaxed) > 0 && shape.as_rect().is_none() {
            DESCRIBE.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
            let curves = shape
                .path_elements(0.1)
                .filter(|el| matches!(el, kurbo::PathEl::CurveTo(..) | kurbo::PathEl::QuadTo(..)))
                .count();
            println!(
                "paint-shape {} bbox {:?} curves {curves} transform {:?}",
                std::any::type_name_of_val(shape),
                shape.bounding_box(),
                transform.as_coeffs()
            );
        }
        let tally = if shape.as_rect().is_some() {
            &mut self.tallies.fill_rect
        } else if is_rounded(shape) {
            &mut self.tallies.fill_rounded
        } else {
            &mut self.tallies.fill_path
        };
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
        let inner = &mut *self.inner;
        timed(&mut self.tallies.shadow, || {
            inner.draw_box_shadow(transform, box_shape, offset, spread, std_dev, color, kind)
        })
    }
}
