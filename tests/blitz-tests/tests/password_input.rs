//! A password input shows one bullet per character of its value. The value itself is edited,
//! submitted and reported to scripts as usual, but never reaches the text that is laid out.

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::node::PASSWORD_MASK;
use blitz_dom::{Document, EventDriver, EventHandler, QualName, local_name, ns};
use blitz_paint::paint_scene;
use blitz_test_harness::{Harness, key_event};
use blitz_traits::events::{BlitzImeEvent, DomEvent, DomEventData, EventState, KeyState, UiEvent};
use blitz_traits::node_id::NodeId;
use keyboard_types::{Key, Modifiers, NamedKey};

#[cfg(target_os = "macos")]
const ACTION: Modifiers = Modifiers::META;
#[cfg(not(target_os = "macos"))]
const ACTION: Modifiers = Modifiers::CONTROL;

fn page(input: &str) -> String {
    format!(
        r#"<html><body style="margin:0; background:#fff">
            <form action="/sign-in">{input}</form>
        </body></html>"#
    )
}

/// The value of the focused input.
fn value(harness: &Harness) -> String {
    let input = harness.focused().unwrap();
    let doc = harness.base();
    let element = doc.get_node(input).unwrap().element_data().unwrap();
    element.text_input_data().unwrap().value()
}

/// The text the focused input lays out and paints.
fn shown(harness: &Harness) -> String {
    let input = harness.focused().unwrap();
    let doc = harness.base();
    let element = doc.get_node(input).unwrap().element_data().unwrap();
    let editor = &element.text_input_data().unwrap().editor;
    editor.raw_text().to_string()
}

fn bullets(count: usize) -> String {
    std::iter::repeat_n(PASSWORD_MASK, count).collect()
}

fn pixels(html: &str) -> Vec<u8> {
    let mut harness = Harness::from_html(html);
    let mut doc = harness.base_mut();
    let (width, height) = (400, 100);
    render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| paint_scene(scene, &mut doc, 1.0, width, height, 0, 0),
        width,
        height,
    )
}

#[test]
fn value_is_painted_as_bullets() {
    let style = "font-size:30px; width:380px; border:0; outline:0; color:#000";
    let input = |attrs: &str| page(&format!(r#"<input style="{style}" {attrs}>"#));

    let password = pixels(&input(r#"type=password value="hunter2""#));
    let masked_text = pixels(&input(&format!(r#"type=text value="{}""#, bullets(7))));
    let plain_text = pixels(&input(r#"type=text value="hunter2""#));
    let empty = pixels(&input("type=text"));

    assert!(password == masked_text, "a password paints as bullets");
    assert!(password != plain_text, "a password doesn't paint its value");
    assert!(password != empty, "the bullets are painted");
}

#[test]
fn typing_edits_the_value_behind_the_mask() {
    let mut harness = Harness::from_html(&page(r#"<input type=password autofocus value="pw">"#));
    assert_eq!(
        (value(&harness), shown(&harness)),
        ("pw".into(), bullets(2))
    );

    harness.press(Key::Named(NamedKey::End));
    harness.type_text("abc");
    assert_eq!(value(&harness), "pwabc");
    assert_eq!(shown(&harness), bullets(5));

    // Edits land where the caret is, not at the end.
    harness.press(Key::Named(NamedKey::ArrowLeft));
    harness.type_text("X");
    assert_eq!(value(&harness), "pwabXc");
    harness.press(Key::Named(NamedKey::Backspace));
    assert_eq!(value(&harness), "pwabc");
    harness.press(Key::Named(NamedKey::Home));
    harness.press(Key::Named(NamedKey::Delete));
    assert_eq!(value(&harness), "wabc");
    assert_eq!(shown(&harness), bullets(4));

    // Characters that take several bytes, or two UTF-16 code units, are one bullet each.
    harness.press_with(Key::Character("a".into()), ACTION);
    harness.type_text("é");
    harness.dispatch(UiEvent::Paste("p\u{1F600}ss".into()));
    assert_eq!(value(&harness), "ép\u{1F600}ss");
    assert_eq!(shown(&harness), bullets(5));
    harness.press(Key::Named(NamedKey::ArrowLeft));
    harness.press(Key::Named(NamedKey::ArrowLeft));
    harness.press(Key::Named(NamedKey::Backspace));
    assert_eq!(value(&harness), "épss");

    // Replacing a selection replaces the same characters of the value.
    harness.press_with(Key::Named(NamedKey::ArrowLeft), Modifiers::SHIFT);
    harness.press_with(Key::Named(NamedKey::ArrowLeft), Modifiers::SHIFT);
    harness.type_text("12");
    harness.type_text("3");
    assert_eq!(value(&harness), "123ss");
    assert_eq!(shown(&harness), bullets(5));

    // The mask has no words in it, so deleting a word deletes back to the start.
    harness.type_text(" two");
    harness.press(Key::Named(NamedKey::ArrowLeft));
    harness.press_with(Key::Named(NamedKey::Backspace), ACTION);
    assert_eq!(value(&harness), "oss");
    assert_eq!(shown(&harness), bullets(3));
}

#[test]
fn composing_text_is_masked_and_joins_the_value_when_committed() {
    let mut harness = Harness::from_html(&page(r#"<input type=password autofocus value="ab">"#));
    harness.press(Key::Named(NamedKey::Home));
    harness.press(Key::Named(NamedKey::ArrowRight));

    harness.ime(BlitzImeEvent::Preedit("かな".into(), Some((6, 6))));
    assert_eq!(value(&harness), "ab");
    assert_eq!(shown(&harness), bullets(4));

    harness.ime(BlitzImeEvent::Commit("仮名".into()));
    assert_eq!(value(&harness), "a仮名b");
    assert_eq!(shown(&harness), bullets(4));

    // A key that arrives while composing drops the composing text rather than the value.
    harness.ime(BlitzImeEvent::Preedit("x".into(), Some((1, 1))));
    harness.press(Key::Named(NamedKey::Backspace));
    assert_eq!(value(&harness), "a仮b");
    assert_eq!(shown(&harness), bullets(3));
}

#[test]
fn changing_the_type_shows_and_hides_the_value() {
    let mut harness =
        Harness::from_html(&page(r#"<input type=password autofocus value="hunter2">"#));
    let input = harness.focused().unwrap();
    let type_attr = QualName::new(None, ns!(), local_name!("type"));
    let set_type = |harness: &mut Harness, value: &str| {
        let mut doc = harness.base_mut();
        doc.mutate().set_attribute(input, type_attr.clone(), value);
        drop(doc);
        harness.pump();
    };

    // Put the caret after "hunt".
    harness.press(Key::Named(NamedKey::End));
    for _ in 0..3 {
        harness.press(Key::Named(NamedKey::ArrowLeft));
    }

    set_type(&mut harness, "text");
    assert_eq!(shown(&harness), "hunter2");
    harness.type_text("-");
    assert_eq!(value(&harness), "hunt-er2");

    set_type(&mut harness, "password");
    assert_eq!(shown(&harness), bullets(8));
    harness.type_text("+");
    assert_eq!(value(&harness), "hunt-+er2");
    assert_eq!(shown(&harness), bullets(9));

    // A value set from code is masked too.
    let value_attr = QualName::new(None, ns!(), local_name!("value"));
    let mut doc = harness.base_mut();
    doc.mutate().set_attribute(input, value_attr, "new");
    drop(doc);
    harness.pump();
    assert_eq!(
        (value(&harness), shown(&harness)),
        ("new".into(), bullets(3))
    );
}

#[test]
fn input_events_carry_the_value() {
    #[derive(Default)]
    struct InputValues(Vec<String>);
    impl EventHandler for &mut InputValues {
        fn handle_event(
            &mut self,
            _chain: &[NodeId],
            event: &mut DomEvent,
            _doc: &mut dyn Document,
            _event_state: &mut EventState,
        ) {
            if let DomEventData::Input(data) = &event.data {
                self.0.push(data.value.clone());
            }
        }
    }

    let mut harness = Harness::from_html(&page(r#"<input type=password autofocus>"#));
    let mut values = InputValues::default();
    let mut doc = harness.base_mut();
    let mut driver = EventDriver::new(&mut *doc, &mut values);
    for key in ["o", "k"] {
        driver.handle_ui_event(UiEvent::KeyDown(key_event(
            Key::Character(key.into()),
            KeyState::Pressed,
            Modifiers::empty(),
        )));
    }
    drop(doc);
    assert_eq!(values.0, ["o", "ok"]);
}
