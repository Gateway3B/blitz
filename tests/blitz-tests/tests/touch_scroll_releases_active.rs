//! A touch that becomes a scroll is no longer a press: what it pressed stops matching
//! `:active` once the page starts scrolling, as in a browser. A tap keeps it pressed until
//! the finger lifts.

use blitz_test_harness::{Harness, HarnessOptions};

fn harness() -> Harness {
    let rows = (0..30)
        .map(|i| format!(r#"<button id="row{i}" class="row">Row {i}</button>"#))
        .collect::<String>();
    Harness::from_html_with(
        &format!(
            r#"<html><head><style>
                body {{ margin: 0 }}
                #list {{ height: 200px; overflow-y: auto }}
                .row {{ display: block; width: 100%; height: 40px; border: 0 }}
            </style></head><body><div id="list">{rows}</div></body></html>"#
        ),
        HarnessOptions {
            width: 200,
            height: 200,
            ..Default::default()
        },
    )
}

fn is_active(harness: &Harness, selector: &str) -> bool {
    harness
        .base()
        .get_node(harness.node(selector))
        .is_some_and(|node| node.is_active())
}

#[test]
fn a_finger_that_scrolls_releases_what_it_pressed() {
    let mut harness = harness();
    harness.touch_down(0, 100.0, 150.0);
    assert!(
        is_active(&harness, "#row3"),
        "the pressed row is not :active"
    );

    for step in 1..=5 {
        harness.touch_move(0, 100.0, 150.0 - 10.0 * step as f32);
    }
    let list = harness.node("#list");
    assert!(
        harness.base().get_node(list).unwrap().scroll_offset().y > 0.0,
        "the list did not scroll"
    );
    assert!(
        !is_active(&harness, "#row3"),
        "the row stayed :active while the list scrolled"
    );
    harness.touch_up(0, 100.0, 100.0);
}

#[test]
fn a_tap_stays_pressed_until_the_finger_lifts() {
    let mut harness = harness();
    harness.touch_down(0, 100.0, 150.0);
    harness.touch_move(0, 101.0, 151.0);
    assert!(
        is_active(&harness, "#row3"),
        "a finger that barely moved released the row"
    );
    harness.touch_up(0, 101.0, 151.0);
    assert!(!is_active(&harness, "#row3"));
}
