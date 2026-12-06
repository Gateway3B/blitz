//! An `<input>`'s `type` attribute is matched ASCII case-insensitively, and a missing or
//! unknown value is the Text state.

use blitz_dom::node::PASSWORD_MASK;
use blitz_test_harness::Harness;

fn page(inputs: &str) -> Harness {
    Harness::from_html(&format!(
        r#"<html><body style="margin:0">{inputs}</body></html>"#
    ))
}

/// The text the input lays out, if it is a text input.
fn shown(harness: &Harness, selector: &str) -> Option<String> {
    let doc = harness.base();
    let element = doc.get_node(harness.node(selector))?.element_data()?;
    let editor = &element.text_input_data()?.editor;
    Some(editor.raw_text().to_string())
}

#[test]
fn input_type_reads_the_state_not_the_attribute() {
    let harness = page(
        r#"<input id=none><input id=upper type=EMAIL><input id=mixed type=ChEcKbOx>
           <input id=bogus type=bogus><input id=empty type=""><button id=button type=submit>"#,
    );
    let input_type = |selector: &str| {
        let doc = harness.base();
        let node = doc.get_node(harness.node(selector)).unwrap();
        node.element_data().unwrap().input_type()
    };
    assert_eq!(input_type("#none"), Some("text"));
    assert_eq!(input_type("#upper"), Some("email"));
    assert_eq!(input_type("#mixed"), Some("checkbox"));
    assert_eq!(input_type("#bogus"), Some("text"));
    assert_eq!(input_type("#empty"), Some("text"));
    assert_eq!(input_type("#button"), None);
}

#[test]
fn uppercase_and_unknown_types_are_text_inputs() {
    let harness = page(
        r#"<input id=text type=text value=abc><input id=upper type=EMAIL value=abc>
           <input id=bogus type=bogus value=abc>"#,
    );
    let text = harness.layout_rect("#text");
    assert!(text.width > 0.0 && text.height > 0.0);
    for selector in ["#upper", "#bogus"] {
        assert_eq!(shown(&harness, selector).as_deref(), Some("abc"));
        let rect = harness.layout_rect(selector);
        assert_eq!((rect.width, rect.height), (text.width, text.height));
    }
}

#[test]
fn other_types_are_matched_in_any_case() {
    let mut harness = page(
        r#"<input id=password type=PASSWORD value=abc><input id=checkbox type=CheckBox>
           <input id=hidden type=HIDDEN value=abc><input id=after>"#,
    );
    let mask: String = std::iter::repeat_n(PASSWORD_MASK, 3).collect();
    assert_eq!(shown(&harness, "#password"), Some(mask));

    assert_eq!(shown(&harness, "#checkbox"), None);
    let checked = |harness: &Harness| {
        let doc = harness.base();
        let node = doc.get_node(harness.node("#checkbox")).unwrap();
        node.element_data().unwrap().checkbox_input_checked()
    };
    assert_eq!(checked(&harness), Some(false));
    harness.click("#checkbox");
    assert_eq!(checked(&harness), Some(true));

    // A hidden input takes no room: the next input starts where it would have.
    assert_eq!(shown(&harness, "#hidden"), None);
    let checkbox = harness.layout_rect("#checkbox");
    assert!(harness.layout_rect("#after").x < checkbox.x + checkbox.width + 20.0);
}

#[test]
fn number_input_is_sized_like_a_text_input() {
    let harness = page(
        r#"<div style="display:flex; align-items:baseline">
               <input id=text type=text value=12><input id=number type=number value=12>
           </div>
           <input id=block type=number style="display:block; border:0; padding:0">"#,
    );
    assert_eq!(shown(&harness, "#number").as_deref(), Some("12"));
    let text = harness.layout_rect("#text");
    let number = harness.layout_rect("#number");
    assert!(text.height > 0.0);
    assert_eq!((number.width, number.height), (text.width, text.height));
    // Both sit on the same baseline.
    assert_eq!(number.y, text.y);
    // Without a border or padding, the height is that of the line of text.
    assert!(harness.layout_rect("#block").height > 10.0);
}
