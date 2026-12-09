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
