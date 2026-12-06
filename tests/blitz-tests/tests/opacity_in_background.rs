//! An element whose only paint is its background color takes its `opacity`
//! in that color's alpha, with no offscreen layer: a fading scrim the size of
//! the screen drawn as a layer doubled a phone GPU's work for the whole fade.

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_paint::paint_scene;

use crate::counting_scene::{CountingScene, HEIGHT, SCALE, WIDTH, document};

const STYLE: &str = "
    body { background: white }
    .scrim { height: 100px; background: rgb(0, 0, 200); opacity: 0.4 }
    .bordered { border: 2px solid red }
    .tinted { height: 100px; background: rgba(0, 0, 200, 0.4) }";

#[test]
fn a_scrim_with_opacity_draws_no_layer() {
    let mut doc = document(STYLE, r#"<div class="scrim"></div>"#);
    assert_eq!(CountingScene::of(&mut doc).layers, 0);
}

#[test]
fn opacity_over_content_still_draws_a_layer() {
    let mut doc = document(STYLE, r#"<div class="scrim"><span>text</span></div>"#);
    assert_eq!(CountingScene::of(&mut doc).layers, 1);
    let mut doc = document(STYLE, r#"<div class="scrim bordered"></div>"#);
    assert_eq!(CountingScene::of(&mut doc).layers, 1);
}

#[test]
fn a_folded_scrim_draws_what_its_color_with_that_alpha_draws() {
    let pixels = |body: &str| {
        let mut doc = document(STYLE, body);
        render_to_buffer::<VelloCpuImageRenderer, _>(
            |scene| paint_scene(scene, &mut doc, SCALE as f64, WIDTH, HEIGHT, 0, 0),
            WIDTH,
            HEIGHT,
        )
    };
    let folded = pixels(r#"<div class="scrim"></div>"#);
    let tinted = pixels(r#"<div class="tinted"></div>"#);
    let most = folded
        .iter()
        .zip(&tinted)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    assert!(most <= 1, "channels differ by up to {most}");
}
