//! Square boxes reach the renderer as rects, which renderers fill without
//! rasterising a path. A list row is a styled `<button>` with a background
//! and a `border-bottom`: both must be rects, so the user-agent stylesheet
//! must not round buttons (browsers compute `border-radius: 0px` for them),
//! and a square solid border is drawn as rects rather than as a path.

use std::sync::Arc;

use anyrender::{
    AntiAliasing, BoxShadowKind, Filter, Glyph, MaskMode, NonUniformRoundedRect,
    NormalizedCoord, PaintRef, PaintScene, RenderContext,
};
use blitz_dom::DocumentConfig;
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_paint::paint_scene;
use blitz_traits::shell::{ColorScheme, Viewport};
use kurbo::{Affine, Shape, Stroke, Vec2};
use peniko::{BlendMode, Color, Fill, FontData, StyleRef};

/// Counts the fills by whether their shape is a rect.
#[derive(Default)]
struct Fills {
    rects: usize,
    paths: usize,
}

impl RenderContext for Fills {}

impl PaintScene for Fills {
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
    }
    fn push_clip_layer(&mut self, _: Fill, _: Affine, _: &impl Shape) {}
    fn push_mask_layer(&mut self, _: Fill, _: MaskMode, _: Affine, _: &impl Shape) {}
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

fn fills(body: &str) -> Fills {
    let html = format!(
        r#"<!DOCTYPE html><html><head><style>
            body {{ margin: 0 }}
            .row {{ display: block; width: 100%; height: 40px; border: 0; background: #eee;
                    border-bottom: 1px solid #999 }}
            .boxed {{ width: 100px; height: 40px; border: 2px solid #333 }}
        </style></head><body>{body}</body></html>"#
    );
    let mut doc = HtmlDocument::from_html(
        &html,
        DocumentConfig {
            viewport: Some(Viewport::new(300, 400, 1.5, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    let mut scene = Fills::default();
    paint_scene(&mut scene, &mut doc, 1.5, 300, 400, 0, 0);
    scene
}

#[test]
fn a_styled_button_row_is_drawn_as_rects() {
    let scene = fills(r#"<button class="row"></button><button class="row"></button>"#);
    assert_eq!(scene.paths, 0, "a square row drew a path");
    // Two backgrounds and two separators (plus the canvas).
    assert!(scene.rects >= 4, "drew {} rects", scene.rects);
}

#[test]
fn a_square_border_on_every_side_is_drawn_as_rects() {
    let scene = fills(r#"<div class="boxed"></div>"#);
    assert_eq!(scene.paths, 0, "a square border drew a path");
    assert!(scene.rects >= 4, "drew {} rects", scene.rects);
}
