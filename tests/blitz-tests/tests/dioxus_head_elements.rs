//! A `DioxusDocument` creates the head elements its components ask for
//! (`document::Style`, `Title`, `Link`, `Meta`) without an embedder providing
//! a `dioxus_document::Document`, so an app styled from the head renders the
//! same headlessly as in a window.

use blitz_test_harness::Harness;
use dioxus_core::prelude::*;
use std::rc::Rc;

fn app() -> Element {
    use_hook(|| {
        let document = consume_context::<Rc<dyn dioxus_document::Document>>();
        document.create_head_element(
            "style",
            &[],
            Some("#box { width: 40px; height: 30px; }".to_string()),
        );
        document.set_title("Headless".to_string());
    });
    rsx! {
        div { id: "box" }
    }
}

#[test]
fn head_elements_are_created_and_styles_apply() {
    let harness = Harness::from_component(app);

    assert_eq!(harness.text_content("head > title"), "Headless");
    let rect = harness.layout_rect("#box");
    assert_eq!((rect.width, rect.height), (40.0, 30.0));
}
