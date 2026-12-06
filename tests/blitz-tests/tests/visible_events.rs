//! A `visible` event tells an observed element when it comes into or goes out of view, as
//! an `IntersectionObserver` with the default options does. Dioxus Native components get it
//! as `onvisible`.

use std::cell::RefCell;
use std::time::{Duration, SystemTime};

use blitz_dom::{Document, EventDriver, EventHandler, NodeId};
use blitz_test_harness::Harness;
use blitz_traits::events::{BlitzRect, DomEvent, DomEventData, EventState};
use dioxus_core::prelude::*;

/// What an `onvisible` handler was given
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    id: &'static str,
    is_intersecting: bool,
    ratio: f64,
    /// `[x, y, width, height]`
    bounds: [f64; 4],
    intersection: [f64; 4],
    root: [f64; 4],
    time: SystemTime,
}

thread_local! {
    /// The `onvisible` events of the test running on this thread
    static SEEN: RefCell<Vec<Seen>> = const { RefCell::new(Vec::new()) };
}

fn record(id: &'static str, event: VisibleEvent) {
    let rect = |rect: VisibleResult<dioxus_html::geometry::PixelsRect>| {
        let rect = rect.unwrap();
        [
            rect.origin.x,
            rect.origin.y,
            rect.size.width,
            rect.size.height,
        ]
    };
    let seen = Seen {
        id,
        is_intersecting: event.is_intersecting().unwrap(),
        ratio: event.get_intersection_ratio().unwrap(),
        bounds: rect(event.get_bounding_client_rect()),
        intersection: rect(event.get_intersection_rect()),
        root: rect(event.get_root_bounds()),
        time: event.get_time().unwrap(),
    };
    SEEN.with_borrow_mut(|all| all.push(seen));
}

/// The events since the last call, as the element's id and whether it was intersecting
fn seen() -> Vec<(&'static str, bool)> {
    SEEN.take()
        .into_iter()
        .map(|seen| (seen.id, seen.is_intersecting))
        .collect()
}

/// A box at the top left of the viewport, which is 800 by 600, whatever margin `body` has
const BOX: &str = "position: absolute; left: 0; top: 0; width: 200px;";

#[test]
fn an_element_in_view_is_told_once() {
    fn app() -> Element {
        rsx! {
            div { style: "{BOX}",
                div { style: "height: 50px", onvisible: |event| record("shown", event) }
                div { style: "height: 50px; display: none", onvisible: |event| record("none", event) }
            }
        }
    }

    let mut harness = Harness::from_component(app);
    // An element with no box is told too, that it is not in view
    assert_eq!(seen(), [("shown", true), ("none", false)]);

    harness.pump();
    harness.set_viewport_size(700, 500);
    assert_eq!(seen(), []);
}

#[test]
fn scrolling_a_container_shows_and_hides_an_element() {
    fn app() -> Element {
        rsx! {
            div { id: "scroller", style: "{BOX} height: 200px; overflow: auto",
                div { style: "height: 300px" }
                div { style: "height: 50px", onvisible: |event| record("target", event) }
            }
        }
    }

    // The target is inside the viewport from the start, and below the fold of the scroller
    let mut harness = Harness::from_component(app);
    assert_eq!(seen(), [("target", false)]);

    // Scrolling part of the way does not reach it
    harness.wheel_at(100.0, 100.0, 0.0, -60.0);
    assert_eq!(seen(), []);

    harness.wheel_at(100.0, 100.0, 0.0, -60.0);
    let scroller = harness.node("#scroller");
    assert_eq!(
        harness.base().get_node(scroller).unwrap().scroll_offset().y,
        120.0
    );
    assert_eq!(seen(), [("target", true)]);

    harness.wheel_at(100.0, 100.0, 0.0, 120.0);
    assert_eq!(seen(), [("target", false)]);
}

#[test]
fn an_element_clipped_out_by_an_ancestor_is_not_in_view() {
    fn app() -> Element {
        rsx! {
            div { style: "{BOX} height: 100px; overflow: hidden",
                div { style: "height: 150px" }
                div { style: "height: 50px", onvisible: |event| record("clipped", event) }
            }
            // An absolutely positioned box is clipped by its containing block, and this
            // one's is not the box with `overflow: hidden` but the box around that
            div { style: "{BOX} top: 300px",
                div { style: "height: 100px; overflow: hidden",
                    div {
                        style: "position: absolute; top: 150px; height: 50px; width: 50px",
                        onvisible: |event| record("escaped", event),
                    }
                }
            }
        }
    }

    Harness::from_component(app);
    assert_eq!(seen(), [("clipped", false), ("escaped", true)]);
}

#[test]
fn a_sentinel_with_no_height_at_the_end_of_a_list() {
    fn app() -> Element {
        rsx! {
            div { id: "scroller", style: "{BOX} height: 200px; overflow: auto",
                div { style: "height: 500px" }
                div { style: "height: 0", onvisible: |event| record("sentinel", event) }
            }
        }
    }

    let mut harness = Harness::from_component(app);
    assert_eq!(seen(), [("sentinel", false)]);

    // Scrolled to the end, the sentinel lies on the bottom edge of the scroller. A box with
    // no area that touches what clips it is in view, all of it.
    harness.wheel_at(100.0, 100.0, 0.0, -250.0);
    assert_eq!(seen(), []);
    harness.wheel_at(100.0, 100.0, 0.0, -250.0);
    let events = SEEN.take();
    assert_eq!(events.len(), 1);
    assert!(events[0].is_intersecting);
    assert_eq!(events[0].ratio, 1.0);
    assert_eq!(events[0].bounds, [0.0, 200.0, 200.0, 0.0]);
    assert_eq!(events[0].intersection, [0.0, 200.0, 200.0, 0.0]);

    harness.wheel_at(100.0, 100.0, 0.0, 10.0);
    assert_eq!(seen(), [("sentinel", false)]);
}

#[test]
fn a_removed_element_is_told_nothing_more() {
    fn app() -> Element {
        let mut shown = use_signal(|| true);
        rsx! {
            div { id: "scroller", style: "{BOX} height: 200px; overflow: auto",
                div { style: "height: 300px" }
                if shown() {
                    div { style: "height: 50px", onvisible: |event| record("target", event) }
                }
            }
            button { id: "toggle", style: "{BOX} top: 300px", onclick: move |_| shown.toggle(), "toggle" }
        }
    }

    let mut harness = Harness::from_component(app);
    assert_eq!(seen(), [("target", false)]);

    // Scrolling to where it was would have shown it
    harness.click("#toggle");
    harness.wheel_at(100.0, 100.0, 0.0, -150.0);
    harness.set_viewport_size(700, 500);
    assert_eq!(seen(), []);
    assert!(!harness.base().has_pending_events());

    // Put back, it is a new element and is told where it is
    harness.click("#toggle");
    assert_eq!(seen(), [("target", true)]);
}

#[test]
fn the_rects_of_an_element_partly_in_view() {
    fn app() -> Element {
        rsx! {
            div { style: "{BOX} left: 20px; top: 10px; height: 100px; border: 5px solid; overflow: hidden",
                div { style: "height: 60px" }
                div { style: "height: 80px; width: 100px", onvisible: |event| record("target", event) }
            }
        }
    }

    let before = SystemTime::now() - Duration::from_secs(1);
    Harness::from_component(app);
    let events = SEEN.take();
    assert_eq!(events.len(), 1);
    let event = &events[0];
    assert!(event.is_intersecting);
    // The lower half is outside the padding box of the box that clips it
    assert_eq!(event.bounds, [25.0, 75.0, 100.0, 80.0]);
    assert_eq!(event.intersection, [25.0, 75.0, 100.0, 40.0]);
    assert_eq!(event.ratio, 0.5);
    assert_eq!(event.root, [0.0, 0.0, 800.0, 600.0]);
    assert!(event.time > before && event.time < before + Duration::from_secs(60));
}

#[derive(Clone, Default)]
struct Recorder(std::rc::Rc<RefCell<Vec<(NodeId, bool)>>>);

impl EventHandler for Recorder {
    fn handle_event(
        &mut self,
        chain: &[NodeId],
        event: &mut DomEvent,
        _doc: &mut dyn Document,
        _event_state: &mut EventState,
    ) {
        if let DomEventData::Visible(data) = event.data {
            assert_eq!(chain, [event.target], "visible does not bubble");
            assert!(!event.cancelable);
            self.0
                .borrow_mut()
                .push((event.target, data.is_intersecting));
        }
    }
}

/// Resolve the document and return the `visible` events that queued
fn resolve(doc: &mut blitz_dom::BaseDocument) -> Vec<(NodeId, bool)> {
    doc.resolve(0.0);
    let recorder = Recorder::default();
    EventDriver::new(doc, recorder.clone()).flush_pending_events();
    recorder.0.take()
}

#[test]
fn observing_is_counted_and_starts_afresh_for_a_node_put_back() {
    let mut harness = Harness::from_html(
        r#"<html><body style="margin: 0">
            <div id="a" style="height: 50px"></div>
            <div style="height: 1000px"></div>
            <div id="b" style="height: 50px"></div>
        </body></html>"#,
    );
    let (a, b) = (harness.node("#a"), harness.node("#b"));
    let body = harness.node("body");
    let mut doc = harness.base_mut();

    // Told in the order they were observed in
    doc.observe_visibility(b);
    doc.observe_visibility(a);
    doc.observe_visibility(a);
    assert_eq!(resolve(&mut doc), [(b, false), (a, true)]);
    assert_eq!(resolve(&mut doc), []);

    // Scrolling the viewport swaps them
    doc.set_viewport_scroll(blitz_dom::Point { x: 0.0, y: 500.0 });
    assert_eq!(resolve(&mut doc), [(b, true), (a, false)]);

    // Out of the document a node is told nothing, and it is told again once back in
    doc.mutate().remove_node(b);
    assert_eq!(resolve(&mut doc), []);
    doc.mutate().append_children(body, &[b]);
    assert_eq!(resolve(&mut doc), [(b, true)]);

    // `a` was observed twice
    doc.unobserve_visibility(b);
    doc.unobserve_visibility(a);
    doc.set_viewport_scroll(blitz_dom::Point { x: 0.0, y: 0.0 });
    assert_eq!(resolve(&mut doc), [(a, true)]);
    doc.unobserve_visibility(a);
    doc.set_viewport_scroll(blitz_dom::Point { x: 0.0, y: 500.0 });
    assert_eq!(resolve(&mut doc), []);
}

/// The fields are plain data, for an embedder with no Dioxus to convert them
#[test]
fn the_event_carries_the_rects() {
    let mut harness = Harness::from_html(
        r#"<html><body style="margin: 0"><div id="a" style="width: 1000px; height: 50px"></div></body></html>"#,
    );
    let a = harness.node("#a");
    let mut doc = harness.base_mut();
    doc.observe_visibility(a);
    doc.resolve(0.0);
    let event = doc.pop_pending_event().unwrap();
    let DomEventData::Visible(data) = event.data else {
        panic!("not a visible event");
    };
    let rect = |x, y, width, height| BlitzRect {
        x,
        y,
        width,
        height,
    };
    assert_eq!(data.bounding_client_rect, rect(0.0, 0.0, 1000.0, 50.0));
    assert_eq!(data.intersection_rect, rect(0.0, 0.0, 800.0, 50.0));
    assert_eq!(data.intersection_ratio, 0.8);
    assert_eq!(data.root_bounds, rect(0.0, 0.0, 800.0, 600.0));
}
