//! A [`PaintScene`] that draws nothing and counts what it is asked to draw,
//! for tests about the commands a page turns into.

use std::sync::Arc;

use anyrender::{
    AntiAliasing, BoxShadowKind, Filter, Glyph, MaskMode, NonUniformRoundedRect, NormalizedCoord,
    PaintRef, PaintScene, RenderContext,
};
use blitz_dom::{BaseDocument, DocumentConfig};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_paint::paint_scene;
use blitz_traits::shell::{ColorScheme, Viewport};
use kurbo::{Affine, Shape, Stroke, Vec2};
use peniko::{BlendMode, Color, Fill, FontData, StyleRef};

pub(crate) const WIDTH: u32 = 300;
pub(crate) const HEIGHT: u32 = 400;
pub(crate) const SCALE: f32 = 1.5;

#[derive(Default)]
pub(crate) struct CountingScene {
    /// Fills of a shape that is a rect.
    pub(crate) rects: usize,
    /// Fills of any other shape, and strokes.
    pub(crate) paths: usize,
    /// Layers drawn offscreen (`push_layer`), not clips.
    pub(crate) layers: usize,
}

impl CountingScene {
    /// Paints `doc` and counts.
    pub(crate) fn of(doc: &mut BaseDocument) -> Self {
        let mut scene = Self::default();
        paint_scene(&mut scene, doc, SCALE as f64, WIDTH, HEIGHT, 0, 0);
        scene
    }
}

/// A document of `style` and `body`, styled and laid out.
pub(crate) fn document(style: &str, body: &str) -> HtmlDocument {
    let html = format!(
        r#"<!DOCTYPE html><html><head><style>body {{ margin: 0 }} {style}</style></head><body>{body}</body></html>"#
    );
    let mut doc = HtmlDocument::from_html(
        &html,
        DocumentConfig {
            viewport: Some(Viewport::new(WIDTH, HEIGHT, SCALE, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    doc
}

impl RenderContext for CountingScene {}

impl PaintScene for CountingScene {
    fn reset(&mut self) {}
    fn push_layer(
        &mut self,
        _: Fill,
        _: impl Into<BlendMode>,
        _: f32,
        _: Affine,
        _: &impl Shape,
        _: Option<Arc<Filter>>,
        _: Option<Arc<Filter>>,
    ) {
        self.layers += 1;
    }
    fn push_clip_layer(&mut self, _: Fill, _: Affine, _: &impl Shape) {}
    fn push_mask_layer(&mut self, _: Fill, _: MaskMode, _: Affine, _: &impl Shape) {
        self.layers += 1;
    }
    fn pop_layer(&mut self) {}
    fn stroke<'a>(
        &mut self,
        _: &Stroke,
        _: Affine,
        _: impl Into<PaintRef<'a>>,
        _: Option<Affine>,
        _: &impl Shape,
        _: AntiAliasing,
    ) {
        self.paths += 1;
    }
    fn fill<'a>(
        &mut self,
        _: Fill,
        _: Affine,
        _: impl Into<PaintRef<'a>>,
        _: Option<Affine>,
        shape: &impl Shape,
        _: AntiAliasing,
    ) {
        if shape.as_rect().is_some() {
            self.rects += 1;
        } else {
            self.paths += 1;
        }
    }
    fn draw_glyphs<'a, 's: 'a>(
        &'s mut self,
        _: &'a FontData,
        _: f32,
        _: bool,
        _: &'a [NormalizedCoord],
        _: Vec2,
        _: impl Into<StyleRef<'a>>,
        _: impl Into<PaintRef<'a>>,
        _: f32,
        _: Affine,
        _: Option<Affine>,
        _: impl Iterator<Item = Glyph> + Clone,
        _: AntiAliasing,
    ) {
    }
    fn draw_box_shadow(
        &mut self,
        _: Affine,
        _: &NonUniformRoundedRect,
        _: Vec2,
        _: f64,
        _: f64,
        _: Color,
        _: BoxShadowKind,
    ) {
    }
}
