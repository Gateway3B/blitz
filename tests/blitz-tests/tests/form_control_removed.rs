//! A form control removed from the page leaves its form: Enter in another
//! of the form's fields then submits without reaching for the removed one
//! (it panicked with an invalid node id in tawny's search, on a Galaxy Tab A,
//! 2026-12-09).

use blitz_test_harness::Harness;
use keyboard_types::{Key, NamedKey};

#[test]
fn enter_after_a_sibling_field_was_removed() {
    let mut harness = Harness::from_html(
        r#"<html><body><form action="/search">
            <input id=query type=search><input id=extra type=text>
        </form></body></html>"#,
    );
    let extra = harness.node("#extra");
    harness.base_mut().mutate().remove_and_drop_node(extra);
    harness.pump();
    harness.click("#query");
    harness.type_text("bunny");
    harness.press(Key::Named(NamedKey::Enter));
    assert!(harness.focused().is_some());
}

/// A control added to a form and removed again in one batch of changes (a
/// Dioxus render that replaces a list) is gone by the time the batch sets
/// form owners: it panicked with an invalid node id opening a video from
/// tawny's search results on Dioxus Native (2026-12-09).
#[test]
fn a_control_added_and_removed_in_one_batch() {
    let mut harness = Harness::from_html(r#"<html><body><form id=f></form></body></html>"#);
    let form = harness.node("#f");
    {
        let mut doc = harness.base_mut();
        let mut mutator = doc.mutate();
        let name = blitz_dom::QualName::new(None, blitz_dom::ns!(html), "input".into());
        let input = mutator.create_element(name, Vec::new());
        mutator.append_children(form, &[input]);
        mutator.remove_and_drop_node(input);
    }
    harness.pump();
    assert!(harness.base().get_node(form).is_some());
}
