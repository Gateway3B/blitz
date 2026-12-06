//! A focused field that a soft keyboard would cover is scrolled into the area
//! above it, through every box that clips it, `overflow: hidden` ones included,
//! as `scrollIntoView` scrolls them.

use blitz_test_harness::{Harness, HarnessOptions};

fn page() -> Harness {
    Harness::from_html_with(
        "<html><head><style>body { margin: 0 } \
         .shell { height: 400px; overflow: hidden } \
         .scroll { height: 300px; overflow: auto } \
         .tall { height: 500px } .gap { height: 300px } input { display: block; height: 40px }</style></head><body>\
         <div class=shell><div class=gap></div>\
         <div class=scroll><div class=tall></div><input id=field></div><div class=gap></div></div></body></html>",
        HarnessOptions {
            width: 400,
            height: 400,
            ..Default::default()
        },
    )
}

/// The field's top and bottom in client coordinates.
fn client_span(harness: &Harness) -> (f32, f32) {
    let node = harness.node("#field");
    let doc = harness.base();
    let node = doc.get_node(node).unwrap();
    let top = node.absolute_position(0.0, 0.0).y - doc.viewport_scroll().y as f32;
    (top, top + node.final_layout().size.height)
}

#[test]
fn a_field_is_scrolled_above_the_keyboard_through_hidden_overflow() {
    let mut harness = page();
    let field = harness.node("#field");
    // Below the visible area, two boxes down.
    assert!(client_span(&harness).0 > 400.0);
    // A keyboard covers all below 250px.
    assert!(
        harness
            .base_mut()
            .scroll_into_visible_area(field, 0.0, 250.0)
    );
    harness.pump();
    // Its bottom is a little above the keyboard.
    let (_, bottom) = client_span(&harness);
    assert!(
        (bottom + 16.0 - 250.0).abs() < 1.0,
        "the field ends at {bottom}"
    );
    // Where it is already visible nothing moves.
    assert!(
        !harness
            .base_mut()
            .scroll_into_visible_area(field, 0.0, 250.0)
    );
}
