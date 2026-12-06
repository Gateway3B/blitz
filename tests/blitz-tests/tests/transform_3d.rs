//! 3D transforms are drawn flattened onto the page, as browsers draw them outside a 3D
//! rendering context, with a parent's `perspective` where it has one.

use blitz_test_harness::{Harness, HarnessOptions};

fn rect(style: &str, parent_style: &str) -> [f64; 4] {
    let html = format!(
        "<html><head><style>body {{ margin: 0 }} #p {{ width: 300px; height: 300px; {parent_style} }} \
         #t {{ margin: 100px; width: 100px; height: 100px; {style} }}</style></head>\
         <body><div id=p><div id=t></div></div></body></html>"
    );
    let harness = Harness::from_html_with(&html, HarnessOptions::default());
    let node = harness.node("#t");
    let rect = harness.base().get_client_bounding_rect(node).unwrap();
    [rect.x, rect.y, rect.width, rect.height]
}

fn close(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() < 0.5
}

#[test]
fn rotate_x_without_perspective_squashes_about_the_center() {
    // cos(60deg) = 0.5: half the height, still centered on the box.
    let [x, y, width, height] = rect("transform: rotateX(60deg)", "");
    assert!(close(x, 100.0) && close(width, 100.0), "{x} {width}");
    assert!(close(height, 50.0) && close(y, 125.0), "{y} {height}");
    // So does the `rotate` property about the x axis.
    let [_, _, _, height] = rect("rotate: x 60deg", "");
    assert!(close(height, 50.0), "{height}");
}

#[test]
fn a_3d_translation_without_perspective_moves_nothing_in_depth() {
    let [x, y, width, height] = rect("transform: translate3d(10px, 20px, 500px)", "");
    assert!(close(x, 110.0) && close(y, 120.0), "{x} {y}");
    assert!(
        close(width, 100.0) && close(height, 100.0),
        "{width} {height}"
    );
}

#[test]
fn a_parents_perspective_brings_nearer_things_closer() {
    // 50px nearer at a perspective of 200px: scaled by 200 / 150, about the parent's
    // center, which is the box's center too.
    let [x, _, width, _] = rect("transform: translateZ(50px)", "perspective: 200px");
    assert!(close(width, 100.0 * 200.0 / 150.0), "{width}");
    assert!(close(x + width / 2.0, 150.0), "{x} {width}");
}
