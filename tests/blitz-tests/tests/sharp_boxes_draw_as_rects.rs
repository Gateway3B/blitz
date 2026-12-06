//! Square boxes reach the renderer as rects, which renderers fill without
//! rasterising a path. A list row is a styled `<button>` with a background
//! and a `border-bottom`: both must be rects, so the user-agent stylesheet
//! must not round buttons (browsers compute `border-radius: 0px` for them),
//! and a square solid border is drawn as rects rather than as a path.

use crate::counting_scene::{CountingScene, document};

const STYLE: &str = "
    .row { display: block; width: 100%; height: 40px; border: 0; background: #eee;
           border-bottom: 1px solid #999 }
    .boxed { width: 100px; height: 40px; border: 2px solid #333 }";

#[test]
fn a_styled_button_row_is_drawn_as_rects() {
    let mut doc = document(
        STYLE,
        r#"<button class="row"></button><button class="row"></button>"#,
    );
    let scene = CountingScene::of(&mut doc);
    assert_eq!(scene.paths, 0, "a square row drew a path");
    // Two backgrounds and two separators.
    assert!(scene.rects >= 4, "drew {} rects", scene.rects);
}

#[test]
fn a_square_border_on_every_side_is_drawn_as_rects() {
    let mut doc = document(STYLE, r#"<div class="boxed"></div>"#);
    let scene = CountingScene::of(&mut doc);
    assert_eq!(scene.paths, 0, "a square border drew a path");
    assert!(scene.rects >= 4, "drew {} rects", scene.rects);
}
