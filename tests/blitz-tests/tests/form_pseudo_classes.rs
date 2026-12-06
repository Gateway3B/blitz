//! The pseudo-classes that follow a form control's attributes and value, and the restyle
//! when one of those changes.

use blitz_dom::{QualName, ns};
use blitz_test_harness::Harness;

/// A page whose `#mark` is 20px wide while the control before it matches `selector`.
fn page(selector: &str, controls: &str) -> Harness {
    Harness::from_html(&format!(
        r#"<html><head><style>
            #mark {{ width: 10px; height: 10px }}
            #control:{selector} ~ #mark {{ width: 20px }}
        </style></head><body>{controls}<div id=mark></div></body></html>"#
    ))
}

/// The ids of the elements in the body that match `selector`.
fn matching(harness: &Harness, selector: &str) -> Vec<String> {
    let ids = harness.query_all(&format!("body {selector}"));
    let doc = harness.base();
    ids.into_iter()
        .filter_map(|id| doc.get_node(id)?.attr(blitz_dom::local_name!("id")))
        .map(str::to_string)
        .collect()
}

fn marked(harness: &Harness) -> bool {
    harness.layout_rect("#mark").width == 20.0
}

fn set(harness: &mut Harness, name: &str, value: &str) {
    let control = harness.node("#control");
    let name = QualName::new(None, ns!(), name.into());
    harness
        .base_mut()
        .mutate()
        .set_attribute(control, name, value);
    harness.pump();
}

fn clear(harness: &mut Harness, name: &str) {
    let control = harness.node("#control");
    let name = QualName::new(None, ns!(), name.into());
    harness.base_mut().mutate().clear_attribute(control, name);
    harness.pump();
}

const CONTROLS: &str = r#"
    <input id=text><input id=email type=EMAIL><input id=readonly readonly>
    <input id=disabled disabled><input id=checkbox type=checkbox readonly>
    <input id=submit type=submit><textarea id=area></textarea>
    <textarea id=area-readonly readonly></textarea><select id=select></select>
    <button id=button></button><p id=p></p>"#;

#[test]
fn read_write_matches_editable_text_controls_and_read_only_everything_else() {
    let harness = page("read-only", CONTROLS);
    assert_eq!(matching(&harness, ":read-write"), ["text", "email", "area"]);
    assert_eq!(
        matching(&harness, ":read-only"),
        [
            "readonly",
            "disabled",
            "checkbox",
            "submit",
            "area-readonly",
            "select",
            "button",
            "p",
            "mark"
        ]
    );
}

#[test]
fn read_only_follows_the_readonly_disabled_and_type_attributes() {
    let mut harness = page("read-only", "<input id=control>");
    assert!(!marked(&harness));
    for attribute in ["readonly", "disabled"] {
        set(&mut harness, attribute, "");
        assert!(marked(&harness), "{attribute} makes the input read-only");
        clear(&mut harness, attribute);
        assert!(!marked(&harness), "without {attribute} it is editable");
    }
    set(&mut harness, "type", "checkbox");
    assert!(marked(&harness), "a checkbox is read-only");
    set(&mut harness, "type", "search");
    assert!(!marked(&harness));

    let mut harness = page("read-write", "<input id=control readonly>");
    assert!(!marked(&harness));
    clear(&mut harness, "readonly");
    assert!(marked(&harness));
}

#[test]
fn required_and_optional_match_controls_the_attribute_applies_to() {
    let harness = page(
        "required",
        r#"<input id=text required><input id=text-optional>
           <input id=checkbox type=checkbox required><input id=range type=range required>
           <input id=hidden type=hidden><input id=submit type=submit>
           <select id=select required></select><select id=select-optional></select>
           <textarea id=area required></textarea><textarea id=area-optional></textarea>
           <button id=button required></button><p id=p required></p>"#,
    );
    assert_eq!(
        matching(&harness, ":required"),
        ["text", "checkbox", "select", "area"]
    );
    assert_eq!(
        matching(&harness, ":optional"),
        ["text-optional", "select-optional", "area-optional"]
    );
}

#[test]
fn required_follows_the_required_and_type_attributes() {
    let mut harness = page("required", "<input id=control>");
    assert!(!marked(&harness));
    set(&mut harness, "required", "");
    assert!(marked(&harness));
    set(&mut harness, "type", "range");
    assert!(!marked(&harness), "required does not apply to a range");
    set(&mut harness, "type", "email");
    assert!(marked(&harness));
    clear(&mut harness, "required");
    assert!(!marked(&harness));

    let mut harness = page("optional", "<select id=control required></select>");
    assert!(!marked(&harness));
    clear(&mut harness, "required");
    assert!(marked(&harness));
}
