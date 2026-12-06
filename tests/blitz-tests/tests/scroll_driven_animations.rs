//! Animations on scroll and view progress timelines (`animation-timeline: scroll()` and
//! `view()`) follow how far their scroll container is scrolled.

use blitz_dom::ScrollBehavior;
use blitz_test_harness::{Harness, HarnessOptions};

fn page(timeline: &str) -> Harness {
    let html = format!(
        "<html><head><style>body {{ margin: 0 }} \
         .scroller {{ height: 100px; overflow-y: scroll }} \
         .spacer {{ height: 100px }} \
         #subject {{ height: 20px; animation: fade linear both; animation-timeline: {timeline} }} \
         @keyframes fade {{ from {{ opacity: 0 }} to {{ opacity: 1 }} }}</style></head><body>\
         <div class=scroller><div class=spacer></div><div id=subject></div><div class=spacer></div></div>\
         </body></html>"
    );
    let mut harness = Harness::from_html_with(&html, HarnessOptions::default());
    // The animation starts in the first style pass, and takes its place on the next.
    harness.pump();
    harness.pump();
    harness
}

fn scroll_to(harness: &mut Harness, y: f64) {
    let scroller = harness.node(".scroller");
    harness
        .base_mut()
        .scroll_to(scroller, 0.0, y, ScrollBehavior::Instant);
    harness.pump();
}

fn opacity(harness: &Harness) -> f32 {
    let node = harness.node("#subject");
    let doc = harness.base();
    doc.get_node(node)
        .unwrap()
        .primary_styles()
        .unwrap()
        .get_effects()
        .opacity
}

fn close(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 0.01
}

#[test]
fn a_view_timeline_runs_while_its_subject_crosses_the_scrollport() {
    // `cover`: 0 as the subject's top meets the scrollport's bottom (no scroll: it is
    // 100px down a 100px scrollport), 1 as its bottom leaves the top (scrolled 120px).
    let mut harness = page("view()");
    assert!(close(opacity(&harness), 0.0), "{}", opacity(&harness));
    scroll_to(&mut harness, 60.0);
    assert!(close(opacity(&harness), 0.5), "{}", opacity(&harness));
    scroll_to(&mut harness, 120.0);
    assert!(close(opacity(&harness), 1.0), "{}", opacity(&harness));
    scroll_to(&mut harness, 30.0);
    assert!(close(opacity(&harness), 0.25), "{}", opacity(&harness));
}

#[test]
fn a_scroll_timeline_runs_over_its_scroll_range() {
    // 220px of content in a 100px scrollport: 120px to scroll.
    let mut harness = page("scroll()");
    assert!(close(opacity(&harness), 0.0), "{}", opacity(&harness));
    scroll_to(&mut harness, 90.0);
    assert!(close(opacity(&harness), 0.75), "{}", opacity(&harness));
}

#[test]
fn a_timeline_animation_does_not_keep_the_page_redrawing() {
    let harness = page("view()");
    assert!(!harness.base().is_animating());
}
