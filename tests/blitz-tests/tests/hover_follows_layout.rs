//! When layout or scrolling moves content under a mouse, what is under it becomes hovered.
//! Not under a finger: a finger hovers what it touches, when it touches it, as in a browser.

use blitz_dom::ScrollBehavior;
use blitz_test_harness::{Harness, HarnessOptions};

fn harness() -> Harness {
    let rows = (0..20)
        .map(|i| format!(r#"<div id="row{i}" class="row">Row {i}</div>"#))
        .collect::<String>();
    Harness::from_html_with(
        &format!(
            r#"<html><head><style>
                body {{ margin: 0 }}
                #list {{ height: 200px; overflow-y: auto }}
                .row {{ height: 40px }}
            </style></head><body><div id="list">{rows}</div></body></html>"#
        ),
        HarnessOptions {
            width: 200,
            height: 200,
            ..Default::default()
        },
    )
}

fn scroll_list_by_two_rows(harness: &mut Harness) {
    let list = harness.node("#list");
    harness
        .base_mut()
        .scroll_to(list, 0.0, 80.0, ScrollBehavior::Instant);
    harness.pump();
}

#[test]
fn content_moving_under_a_mouse_is_hovered() {
    let mut harness = harness();
    harness.move_mouse_to(100.0, 50.0);
    assert_eq!(harness.hovered(), Some(harness.node("#row1")));
    scroll_list_by_two_rows(&mut harness);
    assert_eq!(harness.hovered(), Some(harness.node("#row3")));
}

#[test]
fn content_moving_under_a_finger_is_not_hovered() {
    let mut harness = harness();
    harness.touch_down(0, 100.0, 50.0);
    assert_eq!(harness.hovered(), Some(harness.node("#row1")));
    scroll_list_by_two_rows(&mut harness);
    assert_eq!(harness.hovered(), Some(harness.node("#row1")));
    harness.touch_up(0, 100.0, 50.0);
}
