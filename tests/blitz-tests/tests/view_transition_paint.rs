//! A view transition on screen: the old state stays put while the DOM
//! changes, then a named element's group moves from its old box to its new
//! one, its old image fading out and its new one in, over the root's.

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::BaseDocument;
use blitz_paint::paint_scene;
use blitz_test_harness::{Harness, HarnessOptions};

const WIDTH: u32 = 200;
const HEIGHT: u32 = 100;

fn page() -> Harness {
    Harness::from_html_with(
        "<html><head><style>
            body { margin: 0; background: white }
            #card { position: absolute; left: 0; top: 0; width: 50px; height: 50px;
                    background: rgb(255, 0, 0); view-transition-name: card }
            ::view-transition-group(*) { animation-duration: 1s; animation-timing-function: linear }
        </style></head><body><div id=card></div></body></html>",
        HarnessOptions {
            width: WIDTH,
            height: HEIGHT,
            scale: 1.0,
            ..Default::default()
        },
    )
}

fn render(doc: &mut BaseDocument) -> Vec<u8> {
    render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| paint_scene(scene, doc, 1.0, WIDTH, HEIGHT, 0, 0),
        WIDTH,
        HEIGHT,
    )
}

fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * WIDTH + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2]]
}

const WHITE: [u8; 3] = [255, 255, 255];
const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];

#[test]
fn a_named_element_moves_and_cross_fades_between_its_states() {
    let mut harness = page();
    assert!(harness.base_mut().start_view_transition());
    harness.pump();
    // The next frame records the old images and still shows the old page.
    let frame = render(&mut harness.base_mut());
    assert!(harness.base().view_transition_ready_for_update());
    assert_eq!(pixel(&frame, 25, 25), RED);

    let card = harness.node("#card");
    harness.base_mut().set_style_property(card, "left", "150px");
    harness
        .base_mut()
        .set_style_property(card, "background", "rgb(0, 0, 255)");
    harness.pump();
    // While the DOM changes, the old state stays on screen.
    let frame = render(&mut harness.base_mut());
    assert_eq!(pixel(&frame, 25, 25), RED, "the old card holds");
    assert_eq!(
        pixel(&frame, 175, 25),
        WHITE,
        "the new card is not shown yet"
    );

    harness.base_mut().view_transition_update_done();
    harness.tick(0.0);
    harness.tick(0.0);
    let frame = render(&mut harness.base_mut());
    assert_eq!(pixel(&frame, 25, 25), RED, "it starts from the old box");
    // The animations start on the frame after the tree is first painted.
    harness.tick(0.0);

    harness.tick(0.5);
    let frame = render(&mut harness.base_mut());
    let middle = pixel(&frame, 100, 25);
    assert!(
        middle[0] > 40 && middle[2] > 40,
        "half way it is both red and blue: {middle:?}"
    );
    assert_eq!(
        pixel(&frame, 25, 25),
        WHITE,
        "the root's images have no card"
    );
    assert_eq!(pixel(&frame, 175, 25), WHITE);

    harness.tick(0.4);
    harness.tick(0.2);
    // The frame after the animations finish lets go of the tree.
    harness.tick(0.016);
    assert_eq!(harness.base().view_transition_phase(), None);
    let frame = render(&mut harness.base_mut());
    assert_eq!(pixel(&frame, 175, 25), BLUE);
    assert_eq!(pixel(&frame, 25, 25), WHITE);
}

/// A renderer that makes textures: `render_to_resource` keeps the scene, and a fill with
/// its resource draws it there, so the pixels are as a GPU renderer's would be. Counts
/// the textures made, and which are freed.
mod texture_renderer {
    use anyrender::recording::Scene as Recording;
    use anyrender::{
        AntiAliasing, Filter, Glyph, MaskMode, NormalizedCoord, Paint, PaintRef, PaintScene,
        RenderContext, ResourceId,
    };
    use kurbo::{Affine, Shape, Stroke, Vec2};
    use peniko::{BlendMode, Color, Fill, FontData, StyleRef};
    use std::collections::HashMap;
    use std::sync::Arc;

    #[derive(Default)]
    pub struct TextureScene {
        pub scene: Recording,
        pub textures: HashMap<ResourceId, (Recording, f64, f64)>,
        pub made: usize,
    }

    impl RenderContext for TextureScene {
        fn unregister_resource(&mut self, resource_id: ResourceId) {
            self.textures.remove(&resource_id);
        }

        fn render_to_resource(
            &mut self,
            scene: &Recording,
            width: u32,
            height: u32,
        ) -> Option<ResourceId> {
            let id = ResourceId::new();
            self.made += 1;
            self.textures
                .insert(id, (scene.clone(), f64::from(width), f64::from(height)));
            Some(id)
        }
    }

    impl PaintScene for TextureScene {
        fn reset(&mut self) {
            self.scene.reset();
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
            self.scene
                .push_layer(fill, blend, alpha, transform, clip, filter, backdrop_filter);
        }

        fn push_clip_layer(&mut self, fill: Fill, transform: Affine, clip: &impl Shape) {
            self.scene.push_clip_layer(fill, transform, clip);
        }

        fn push_mask_layer(
            &mut self,
            fill: Fill,
            mode: MaskMode,
            transform: Affine,
            clip: &impl Shape,
        ) {
            self.scene.push_mask_layer(fill, mode, transform, clip);
        }

        fn pop_layer(&mut self) {
            self.scene.pop_layer();
        }

        fn stroke<'a>(
            &mut self,
            style: &Stroke,
            transform: Affine,
            brush: impl Into<PaintRef<'a>>,
            brush_transform: Option<Affine>,
            shape: &impl Shape,
            anti_aliasing: AntiAliasing,
        ) {
            self.scene.stroke(
                style,
                transform,
                brush,
                brush_transform,
                shape,
                anti_aliasing,
            );
        }

        fn fill<'a>(
            &mut self,
            style: Fill,
            transform: Affine,
            brush: impl Into<PaintRef<'a>>,
            brush_transform: Option<Affine>,
            shape: &impl Shape,
            anti_aliasing: AntiAliasing,
        ) {
            let brush = brush.into();
            if let Paint::Resource(image) = &brush {
                let (texture, width, height) = self
                    .textures
                    .get(&image.image)
                    .expect("drawn after it was freed")
                    .clone();
                let rect = kurbo::Rect::new(0.0, 0.0, width, height);
                self.scene.push_clip_layer(Fill::NonZero, transform, &rect);
                texture.replay(&mut self.scene, transform);
                self.scene.pop_layer();
                return;
            }
            self.scene.fill(
                style,
                transform,
                brush,
                brush_transform,
                shape,
                anti_aliasing,
            );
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
            anti_aliasing: AntiAliasing,
        ) {
            self.scene.draw_glyphs(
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
            );
        }

        fn draw_box_shadow(
            &mut self,
            transform: Affine,
            box_shape: &anyrender::NonUniformRoundedRect,
            offset: Vec2,
            spread: f64,
            std_dev: f64,
            color: Color,
            kind: anyrender::BoxShadowKind,
        ) {
            self.scene
                .draw_box_shadow(transform, box_shape, offset, spread, std_dev, color, kind);
        }
    }
}

/// Paint a frame through the texture renderer, then the pixels it draws.
fn render_with_textures(
    doc: &mut BaseDocument,
    renderer: &mut texture_renderer::TextureScene,
) -> Vec<u8> {
    for id in doc.take_released_textures() {
        anyrender::RenderContext::unregister_resource(
            renderer,
            anyrender::ResourceId::from_ffi(id),
        );
    }
    anyrender::PaintScene::reset(renderer);
    paint_scene(renderer, doc, 1.0, WIDTH, HEIGHT, 0, 0);
    let scene = renderer.scene.clone();
    render_to_buffer::<VelloCpuImageRenderer, _>(
        |painter| scene.replay(painter, kurbo::Affine::IDENTITY),
        WIDTH,
        HEIGHT,
    )
}

#[test]
fn images_are_drawn_from_textures_made_once_and_freed_after() {
    let mut harness = page();
    let mut renderer = texture_renderer::TextureScene::default();
    assert!(harness.base_mut().start_view_transition());
    harness.pump();
    render_with_textures(&mut harness.base_mut(), &mut renderer);
    let frame = render_with_textures(&mut harness.base_mut(), &mut renderer);
    assert_eq!(
        pixel(&frame, 25, 25),
        RED,
        "the old card holds, from its texture"
    );
    let old_textures = renderer.made;
    assert_eq!(
        old_textures, 2,
        "one texture for each old image: the root and the card"
    );

    let card = harness.node("#card");
    harness.base_mut().set_style_property(card, "left", "150px");
    harness
        .base_mut()
        .set_style_property(card, "background", "rgb(0, 0, 255)");
    harness.pump();
    harness.base_mut().view_transition_update_done();
    harness.tick(0.0);
    harness.tick(0.0);
    render_with_textures(&mut harness.base_mut(), &mut renderer);
    harness.tick(0.0);
    harness.tick(0.5);
    let frame = render_with_textures(&mut harness.base_mut(), &mut renderer);
    let middle = pixel(&frame, 100, 25);
    assert!(
        middle[0] > 40 && middle[2] > 40,
        "half way it is both red and blue, from textures: {middle:?}"
    );
    assert_eq!(
        renderer.made,
        old_textures + 2,
        "the new images are made once while the elements do not change"
    );

    // Something inside the new card changes: its image is made again, the old one freed.
    harness
        .base_mut()
        .set_style_property(card, "background", "rgb(0, 255, 0)");
    harness.tick(0.1);
    let frame = render_with_textures(&mut harness.base_mut(), &mut renderer);
    assert_eq!(
        renderer.made,
        old_textures + 3,
        "the changed card's image is made again"
    );
    let changed = pixel(&frame, 130, 25);
    // Green over the fading red image, over white: no blue left of the old new image.
    assert!(
        changed[1] > changed[0] && changed[1] > changed[2] + 100,
        "the new image is green now: {changed:?}"
    );

    harness.tick(0.4);
    harness.tick(0.2);
    harness.tick(0.016);
    assert_eq!(harness.base().view_transition_phase(), None);
    render_with_textures(&mut harness.base_mut(), &mut renderer);
    assert!(
        renderer.textures.is_empty(),
        "every texture is freed with the transition"
    );
}

/// A slow first frame of the new page does not eat the animation: its clock starts on the
/// frame after the tree is first painted, however long that paint took.
#[test]
fn the_animation_starts_after_the_first_painted_frame() {
    let mut harness = page();
    assert!(harness.base_mut().start_view_transition());
    harness.pump();
    render(&mut harness.base_mut());
    let card = harness.node("#card");
    harness.base_mut().set_style_property(card, "left", "150px");
    harness.pump();
    harness.base_mut().view_transition_update_done();
    harness.tick(0.0);
    harness.tick(0.0);
    // The first frame of the tree, then 0.9 s gone before the next one: a slow paint.
    let frame = render(&mut harness.base_mut());
    assert_eq!(pixel(&frame, 25, 25), RED, "the first frame is the start");
    harness.tick(0.9);
    let frame = render(&mut harness.base_mut());
    assert_eq!(
        pixel(&frame, 25, 25),
        RED,
        "the next frame is still the start, not nine tenths through"
    );
    harness.tick(0.5);
    let frame = render(&mut harness.base_mut());
    assert_ne!(pixel(&frame, 25, 25), RED, "then it moves");
}

/// A captured element's new image includes its z-indexed descendants where they are, here
/// inside a transformed sheet (itself a stacking context) below a header, as Greenside's
/// new-game steps hold segment buttons (`position: relative; z-index: 1`).
#[test]
fn a_new_image_includes_its_z_indexed_descendants() {
    let mut harness = Harness::from_html_with(
        "<html><head><style>
            body { margin: 0; background: white }
            #sheet { transform: translateY(0); height: 100px }
            #header { height: 30px }
            #page { view-transition-name: page; height: 70px; margin-left: 40px }
            #box { position: relative; z-index: 1; width: 50px; height: 50px;
                   background: rgb(0, 0, 255); display: none }
            ::view-transition-group(*) { animation-duration: 1s; animation-timing-function: linear }
        </style></head><body><div id=sheet><div id=header></div><div id=page><div id=box></div></div></div></body></html>",
        HarnessOptions {
            width: WIDTH,
            height: HEIGHT,
            scale: 1.0,
            ..Default::default()
        },
    );
    assert!(harness.base_mut().start_view_transition());
    harness.pump();
    render(&mut harness.base_mut());
    let shown = harness.node("#box");
    harness
        .base_mut()
        .set_style_property(shown, "display", "block");
    harness.pump();
    harness.base_mut().view_transition_update_done();
    harness.tick(0.0);
    harness.tick(0.0);
    render(&mut harness.base_mut());
    // Nearly the whole way through the cross-fade, the new image is all but opaque.
    harness.tick(0.0);
    harness.tick(0.95);
    let frame = render(&mut harness.base_mut());
    // The page is 40px in and 30px down the sheet; the box at its top left.
    let [r, g, b] = pixel(&frame, 65, 55);
    assert!(
        b > 200 && r < 60 && g < 60,
        "the box is in the new image where the page puts it, got {:?}",
        [r, g, b]
    );
}

/// Tawny's pages change under a running transition: results arrive and
/// replace the named element. A captured element that has left the document
/// has nothing to paint, and painting must not reach for it (it panicked with
/// an invalid node id on a Galaxy Tab A, 2026-12-09).
#[test]
fn a_captured_element_removed_mid_transition_is_left_out() {
    // Removed before its old image is recorded
    let mut harness = page();
    assert!(harness.base_mut().start_view_transition());
    harness.pump();
    let card = harness.node("#card");
    harness.base_mut().mutate().remove_and_drop_node(card);
    harness.pump();
    let frame = render(&mut harness.base_mut());
    assert_eq!(pixel(&frame, 25, 25), WHITE);

    // Removed while its new image animates
    let mut harness = page();
    assert!(harness.base_mut().start_view_transition());
    harness.pump();
    render(&mut harness.base_mut());
    harness.base_mut().view_transition_update_done();
    harness.tick(0.0);
    harness.tick(0.0);
    render(&mut harness.base_mut());
    harness.tick(0.0);
    harness.tick(0.3);
    let card = harness.node("#card");
    harness.base_mut().mutate().remove_and_drop_node(card);
    harness.pump();
    render(&mut harness.base_mut());
    harness.tick(0.8);
    harness.tick(0.016);
    let frame = render(&mut harness.base_mut());
    assert_eq!(pixel(&frame, 25, 25), WHITE);
}
