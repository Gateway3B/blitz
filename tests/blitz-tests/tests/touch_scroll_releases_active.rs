//! A touch shows what it pressed as `:active` only once the finger has rested for the tap
//! timeout, as Chrome on Android does: a touch that becomes a scroll before then never
//! presses anything, and one that becomes a scroll after releases it. A tap that lifts
//! sooner still shows its press, briefly.

use blitz_dom::{TOUCH_ACTIVE_DELAY, TOUCH_ACTIVE_HOLD};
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

/// Wait out `duration` and let a frame pass.
fn wait(harness: &mut Harness, duration: std::time::Duration) {
    std::thread::sleep(duration + std::time::Duration::from_millis(20));
    harness.pump();
}

fn scroll(harness: &mut Harness) {
    for step in 1..=5 {
        harness.touch_move(0, 100.0, 150.0 - 10.0 * step as f32);
    }
    let list = harness.node("#list");
    assert!(
        harness.base().get_node(list).unwrap().scroll_offset().y > 0.0,
        "the list did not scroll"
    );
}

#[test]
fn a_finger_that_scrolls_at_once_presses_nothing() {
    let mut harness = harness();
    harness.touch_down(0, 100.0, 150.0);
    assert!(
        !is_active(&harness, "#row3"),
        "pressed before the tap timeout"
    );
    scroll(&mut harness);
    wait(&mut harness, TOUCH_ACTIVE_DELAY);
    assert!(
        !is_active(&harness, "#row3"),
        "the row was pressed by a scroll"
    );
    harness.touch_up(0, 100.0, 100.0);
}

#[test]
fn a_resting_finger_presses_after_the_tap_timeout() {
    let mut harness = harness();
    harness.touch_down(0, 100.0, 150.0);
    harness.touch_move(0, 101.0, 151.0);
    wait(&mut harness, TOUCH_ACTIVE_DELAY);
    assert!(
        is_active(&harness, "#row3"),
        "the rested row is not :active"
    );
    harness.touch_up(0, 101.0, 151.0);
    assert!(!is_active(&harness, "#row3"));
}

#[test]
fn a_finger_that_scrolls_after_pressing_releases_what_it_pressed() {
    let mut harness = harness();
    harness.touch_down(0, 100.0, 150.0);
    wait(&mut harness, TOUCH_ACTIVE_DELAY);
    assert!(is_active(&harness, "#row3"));
    scroll(&mut harness);
    assert!(
        !is_active(&harness, "#row3"),
        "the row stayed :active while the list scrolled"
    );
    harness.touch_up(0, 100.0, 100.0);
}

#[test]
fn a_quick_tap_shows_its_press_briefly() {
    let mut harness = harness();
    harness.touch_down(0, 100.0, 150.0);
    harness.touch_up(0, 100.0, 150.0);
    assert!(is_active(&harness, "#row3"), "a tap shows no press");
    wait(&mut harness, TOUCH_ACTIVE_HOLD);
    assert!(!is_active(&harness, "#row3"), "a tap's press stayed");
}
