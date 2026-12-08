//! A click that checks a checkbox or a radio fires `input` and then `change`, as a
//! browser does. Pages listen for either: g3-ui's radios store their pick on `change`,
//! and without it a native radio looked picked while the page never heard of it.

use blitz_dom::Document;
use blitz_test_harness::Harness;
use dioxus_core::prelude::*;

/// What the page has heard, one line per event.
fn heard<D: Document>(harness: &Harness<D>) -> String {
    let doc = harness.base();
    let log = doc.query_selector("#log").unwrap().unwrap();
    doc.get_node(log).unwrap().text_content()
}

fn controls() -> Element {
    let mut log = use_signal(Vec::<String>::new);
    rsx! {
        input {
            id: "box",
            r#type: "checkbox",
            oninput: move |_| log.write().push("box input".into()),
            onchange: move |_| log.write().push("box change".into()),
        }
        for size in ["small", "large"] {
            input {
                id: "{size}",
                r#type: "radio",
                name: "size",
                oninput: move |_| log.write().push(format!("{size} input")),
                onchange: move |_| log.write().push(format!("{size} change")),
            }
        }
        p { id: "log", {log.read().join(", ")} }
    }
}

#[test]
fn checking_a_checkbox_fires_input_then_change() {
    let mut harness = Harness::from_component(controls);
    harness.click("#box");
    assert_eq!(heard(&harness), "box input, box change");
    harness.click("#box");
    assert_eq!(
        heard(&harness),
        "box input, box change, box input, box change",
        "unchecking is a change too"
    );
}

#[test]
fn a_radio_fires_change_only_when_it_becomes_checked() {
    let mut harness = Harness::from_component(controls);
    harness.click("#small");
    assert_eq!(heard(&harness), "small input, small change");
    // Already checked: nothing changes.
    harness.click("#small");
    assert_eq!(heard(&harness), "small input, small change");
    // The other radio's change; the one it unchecks hears nothing, as in a browser.
    harness.click("#large");
    assert_eq!(
        heard(&harness),
        "small input, small change, large input, large change"
    );
}
