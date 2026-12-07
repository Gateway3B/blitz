//! CSS Scroll Snap: when a finger lets go of a snap container, it glides to rest with a
//! snap area aligned: the nearest one to where a slow drag stopped, or to where a fling
//! would have ended, never past a `scroll-snap-stop: always` area. `scrollend` follows.

use blitz_dom::util::Point;
use blitz_dom::{Document, EventDriver, EventHandler, NodeId};
use blitz_test_harness::{Harness, HarnessOptions};
use blitz_traits::events::{DomEvent, EventState};
use std::{cell::RefCell, rc::Rc, time::Duration};

/// A picker wheel of 60 rows: five 36px rows tall, rows centred, two rows of space at each end.
fn wheel(item_style: &str, snap_type: &str) -> Harness {
    let items: String = (0..60)
        .map(|i| format!(r#"<div class="item" style="height:36px; {item_style}">{i}</div>"#))
        .collect();
    Harness::from_html_with(
        &format!(
            r#"<html><body style="margin:0">
            <div id="wheel" style="height:180px; width:200px; overflow-y:auto; scroll-snap-type:{snap_type}">
                <div style="height:72px"></div>
                {items}
                <div style="height:72px"></div>
            </div>
        </body></html>"#
        ),
        HarnessOptions {
            width: 200,
            height: 400,
            ..Default::default()
        },
    )
}

fn offset(harness: &Harness, id: NodeId) -> f64 {
    harness.base().get_node(id).unwrap().scroll_offset().y
}

/// Let `by` pass on the document's clock, which times flings and glides: the
/// tests run on their own time, not the machine's, which a busy machine
/// would stretch unevenly.
fn advance(harness: &mut Harness, by: Duration) {
    let mut doc = harness.base_mut();
    let now = doc.clock_ms();
    doc.set_clock_ms(Some(now + by.as_secs_f64() * 1000.0));
}

/// Run frames until no scroll animation is left (or two seconds pass).
fn settle(harness: &mut Harness) {
    for _ in 0..250 {
        advance(harness, Duration::from_millis(8));
        harness.tick(0.008);
    }
}

/// Drag a finger up by `distance` px over `steps` moves, `pause` apart, then let go.
fn drag_up(harness: &mut Harness, distance: f32, steps: u32, pause: Duration, hold: bool) {
    let (x, y) = (100.0, 150.0);
    harness.touch_down(0, x, y);
    for step in 1..=steps {
        advance(harness, pause);
        harness.touch_move(0, x, y - distance * step as f32 / steps as f32);
    }
    if hold {
        // Long enough that no fling comes of it.
        advance(harness, Duration::from_millis(150));
    }
    harness.touch_up(0, x, y - distance);
}

#[test]
fn a_slow_drag_settles_on_the_nearest_row() {
    let mut harness = wheel("scroll-snap-align:center", "y mandatory");
    let scroller = harness.node("#wheel");
    // (The scroll starts once the finger has moved past the touch slop: 5px short.)
    drag_up(&mut harness, 50.0, 10, Duration::from_millis(5), true);
    assert_eq!(offset(&harness, scroller), 45.0);
    settle(&mut harness);
    assert_eq!(offset(&harness, scroller), 36.0);

    drag_up(&mut harness, 35.0, 7, Duration::from_millis(5), true);
    assert_eq!(offset(&harness, scroller), 66.0);
    settle(&mut harness);
    assert_eq!(offset(&harness, scroller), 72.0);
}

#[test]
fn a_fling_lands_on_a_row_further_on() {
    let mut harness = wheel("scroll-snap-align:center", "y mandatory");
    let scroller = harness.node("#wheel");
    drag_up(&mut harness, 60.0, 6, Duration::from_millis(8), false);
    let released = offset(&harness, scroller);
    settle(&mut harness);
    let landed = offset(&harness, scroller);
    assert!(landed > released + 36.0, "{released} -> {landed}");
    assert_eq!(landed % 36.0, 0.0, "landed between rows at {landed}");
}

#[test]
fn a_fling_stops_at_an_always_stop() {
    let mut harness = wheel(
        "scroll-snap-align:center; scroll-snap-stop:always",
        "y mandatory",
    );
    let scroller = harness.node("#wheel");
    drag_up(&mut harness, 60.0, 6, Duration::from_millis(8), false);
    settle(&mut harness);
    // Released past the first row's position (36) and short of the third's (108): the
    // fling would go further, but stops at the next row.
    assert_eq!(offset(&harness, scroller), 72.0);
}

#[test]
fn proximity_lets_a_scroll_rest_away_from_rows() {
    let mut harness = wheel("scroll-snap-align:start; height:300px", "y proximity");
    let scroller = harness.node("#wheel");
    // Rows start at 72, 372, ...: 140 is far from either (more than 30% of 180px).
    drag_up(&mut harness, 150.0, 15, Duration::from_millis(5), true);
    assert_eq!(offset(&harness, scroller), 140.0);
    settle(&mut harness);
    assert_eq!(offset(&harness, scroller), 140.0);

    // 320 is near the row at 372.
    drag_up(&mut harness, 190.0, 19, Duration::from_millis(5), true);
    assert_eq!(offset(&harness, scroller), 320.0);
    settle(&mut harness);
    assert_eq!(offset(&harness, scroller), 372.0);
}

#[test]
fn without_scroll_snap_type_a_drag_rests_where_it_stops() {
    let mut harness = wheel("scroll-snap-align:center", "none");
    let scroller = harness.node("#wheel");
    drag_up(&mut harness, 50.0, 10, Duration::from_millis(5), true);
    assert_eq!(offset(&harness, scroller), 45.0);
    settle(&mut harness);
    assert_eq!(offset(&harness, scroller), 45.0);
}

#[test]
fn alignment_picks_the_edge_that_lines_up() {
    let destination = |item_style: &str| {
        let harness = wheel(item_style, "y mandatory");
        let scroller = harness.node("#wheel");
        harness
            .base()
            .snap_destination(
                scroller,
                Point { x: 0.0, y: 0.0 },
                Point { x: 0.0, y: 150.0 },
            )
            .map(|point| point.y)
    };
    // No area asks to be aligned: nothing to snap to.
    assert_eq!(destination("height:100px"), None);
    // Rows of 100px start at 72, 172, 272 in a 180px scrollport. Heading for 150:
    assert_eq!(
        destination("height:100px; scroll-snap-align:start"),
        Some(172.0)
    );
    assert_eq!(
        destination("height:100px; scroll-snap-align:end"),
        Some(192.0)
    );
    assert_eq!(
        destination("height:100px; scroll-snap-align:center"),
        Some(132.0)
    );
}

#[derive(Clone, Default)]
struct RecordingHandler(Rc<RefCell<Vec<(NodeId, &'static str)>>>);

impl EventHandler for RecordingHandler {
    fn handle_event(
        &mut self,
        _chain: &[NodeId],
        event: &mut DomEvent,
        _doc: &mut dyn Document,
        _event_state: &mut EventState,
    ) {
        self.0.borrow_mut().push((event.target, event.name()));
    }
}

#[test]
fn scrollend_follows_the_glide() {
    let mut harness = wheel("scroll-snap-align:center", "y mandatory");
    let scroller = harness.node("#wheel");
    drag_up(&mut harness, 50.0, 10, Duration::from_millis(5), true);
    let handler = RecordingHandler::default();
    for _ in 0..250 {
        advance(&mut harness, Duration::from_millis(8));
        let mut doc = harness.base_mut();
        doc.resolve(0.0);
        EventDriver::new(&mut *doc, handler.clone()).flush_pending_events();
    }
    let events = handler.0.take();
    let ends: Vec<_> = events
        .iter()
        .filter(|(_, name)| *name == "scrollend")
        .collect();
    assert_eq!(ends, [&(scroller, "scrollend")]);
    assert_eq!(events.last(), Some(&(scroller, "scrollend")));
}

#[test]
fn a_fling_into_the_end_stops_animating() {
    // No snapping: a plain fling, aimed past the top of a scroller already at the top.
    let mut harness = wheel("", "none");
    let (x, y) = (100.0, 60.0);
    harness.touch_down(0, x, y);
    for step in 1..=6 {
        advance(&mut harness, Duration::from_millis(8));
        harness.touch_move(0, x, y + 10.0 * step as f32);
    }
    harness.touch_up(0, x, y + 60.0);
    for _ in 0..5 {
        advance(&mut harness, Duration::from_millis(8));
        harness.tick(0.008);
    }
    assert!(
        !harness.base().is_animating(),
        "a fling that can move nothing keeps the document animating"
    );
}

#[test]
fn a_wheel_scroll_settles_on_the_nearest_row_once_the_wheel_stops() {
    let mut harness = wheel("scroll-snap-align:center", "y mandatory");
    let scroller = harness.node("#wheel");
    // Two notches of a mouse wheel: 50px, which leaves the wheel between rows.
    harness.wheel_at(100.0, 90.0, 0.0, -25.0);
    advance(&mut harness, Duration::from_millis(30));
    harness.wheel_at(100.0, 90.0, 0.0, -25.0);
    harness.tick(0.0);
    assert_eq!(offset(&harness, scroller), 50.0);
    // Still turning: no snap yet.
    advance(&mut harness, Duration::from_millis(50));
    harness.tick(0.0);
    assert_eq!(offset(&harness, scroller), 50.0);
    settle(&mut harness);
    assert_eq!(offset(&harness, scroller), 36.0);
}

#[test]
fn without_scroll_snap_type_a_wheel_scroll_rests_where_it_stops() {
    let mut harness = wheel("scroll-snap-align:center", "none");
    let scroller = harness.node("#wheel");
    harness.wheel_at(100.0, 90.0, 0.0, -50.0);
    settle(&mut harness);
    assert_eq!(offset(&harness, scroller), 50.0);
}
