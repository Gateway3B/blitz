//! `overflow: auto` shows a scrollbar only when the content overflows;
//! `overflow: scroll` always does. Scrollbars are overlays, as in mobile
//! browsers, so neither takes space from the content.

use blitz_test_harness::Harness;
use taffy::AbsoluteAxis;

#[test]
fn auto_shows_a_scrollbar_only_when_the_content_overflows() {
    let harness = Harness::from_html(
        "<html><body style='margin:0'>
            <div id=short style='overflow:auto; height:100px; width:100px'><div style='height:50px'></div></div>
            <div id=long style='overflow:auto; height:100px; width:100px'><div style='height:300px'></div></div>
            <div id=scroll style='overflow:scroll; height:100px; width:100px'><div style='height:50px'></div></div>
        </body></html>",
    );
    let wants = |selector: &str| {
        let node = harness.node(selector);
        harness
            .base()
            .get_node(node)
            .unwrap()
            .wants_scrollbar(AbsoluteAxis::Vertical)
    };
    assert!(!wants("#short"));
    assert!(wants("#long"));
    assert!(wants("#scroll"));
    // No gutter: the content keeps the whole width.
    let long = harness.node("#long");
    assert_eq!(harness.base().get_node(long).unwrap().client_width(), 100.0);
}
