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
