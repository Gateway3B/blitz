//! `beforeinput`: dispatched, cancelable, before a text field applies an edit (typing,
//! deleting, pasting, an IME's commit). Preventing it leaves the value as it was: Tally's
//! number fields refuse what is not a digit this way.

use blitz_dom::{Document, EventDriver, EventHandler};
use blitz_test_harness::{Harness, key_event};
use blitz_traits::events::{BlitzImeEvent, DomEvent, DomEventData, EventState, KeyState, UiEvent};
use blitz_traits::node_id::NodeId;
use keyboard_types::{Key, Modifiers, NamedKey};
use std::{cell::RefCell, rc::Rc};

/// A `beforeinput` seen: its input type, its data and the value before it.
type Seen = (String, Option<String>, String);

/// Records each `beforeinput` and prevents those whose data is not all digits.
#[derive(Clone, Default)]
struct DigitsOnly(Rc<RefCell<Vec<Seen>>>);

impl EventHandler for DigitsOnly {
    fn handle_event(
        &mut self,
        _chain: &[NodeId],
        event: &mut DomEvent,
        _doc: &mut dyn Document,
        event_state: &mut EventState,
    ) {
        if let DomEventData::BeforeInput(data) = &event.data {
            assert_eq!(event.name(), "beforeinput");
            assert!(event.cancelable && event.bubbles);
            self.0.borrow_mut().push((
                data.input_type.to_string(),
                data.data.clone(),
                data.value.clone(),
            ));
            if data
                .data
                .as_deref()
                .is_some_and(|text| !text.chars().all(|c| c.is_ascii_digit()))
            {
                event_state.prevent_default();
            }
        }
    }
}

fn field(html: &str) -> Harness {
    let mut harness = Harness::from_html(&format!("<html><body>{html}</body></html>"));
    let input = harness.base().query_selector("#f").unwrap().unwrap();
    harness.base_mut().set_focus_to(input);
    harness.pump();
    harness
}

fn value(harness: &Harness) -> String {
    let input = harness.focused().unwrap();
    let doc = harness.base();
    let element = doc.get_node(input).unwrap().element_data().unwrap();
    element.text_input_data().unwrap().value()
}

fn send(harness: &mut Harness, handler: &DigitsOnly, event: UiEvent) {
    let mut doc = harness.base_mut();
    EventDriver::new(&mut *doc, handler.clone()).handle_ui_event(event);
    drop(doc);
    harness.pump();
}

fn press(harness: &mut Harness, handler: &DigitsOnly, key: Key) {
    send(
        harness,
        handler,
        UiEvent::KeyDown(key_event(key, KeyState::Pressed, Modifiers::empty())),
    );
}

#[test]
fn a_prevented_beforeinput_leaves_the_value() {
    let mut harness = field(r#"<input id="f" type="text">"#);
    let handler = DigitsOnly::default();
    for key in ["1", "a", "2", "-"] {
        press(&mut harness, &handler, Key::Character(key.into()));
    }
    assert_eq!(value(&harness), "12");
    let seen = handler.0.borrow().clone();
    assert_eq!(
        seen,
        [
            ("insertText".into(), Some("1".into()), "".into()),
            ("insertText".into(), Some("a".into()), "1".into()),
            ("insertText".into(), Some("2".into()), "1".into()),
            ("insertText".into(), Some("-".into()), "12".into()),
        ]
    );
}

#[test]
fn deleting_is_announced_with_its_type() {
    let mut harness = field(r#"<input id="f" type="text" value="123">"#);
    let handler = DigitsOnly::default();
    press(&mut harness, &handler, Key::Named(NamedKey::End));
    press(&mut harness, &handler, Key::Named(NamedKey::Backspace));
    press(&mut harness, &handler, Key::Named(NamedKey::Home));
    press(&mut harness, &handler, Key::Named(NamedKey::Delete));
    assert_eq!(value(&harness), "2");
    let types: Vec<String> = handler.0.borrow().iter().map(|e| e.0.clone()).collect();
    // Moving the caret is not an edit
    assert_eq!(types, ["deleteContentBackward", "deleteContentForward"]);
}

#[test]
fn a_line_break_in_a_textarea_is_an_edit_and_enter_in_an_input_is_not() {
    let mut harness = field(r#"<textarea id="f"></textarea>"#);
    let handler = DigitsOnly::default();
    press(&mut harness, &handler, Key::Named(NamedKey::Enter));
    assert_eq!(handler.0.borrow()[0].0, "insertLineBreak");

    let mut harness = field(r#"<form><input id="f" type="text"></form>"#);
    let handler = DigitsOnly::default();
    press(&mut harness, &handler, Key::Named(NamedKey::Enter));
    assert!(handler.0.borrow().is_empty());
}

#[test]
fn an_ime_commit_and_a_paste_are_announced_and_can_be_refused() {
    let mut harness = field(r#"<input id="f" type="text">"#);
    let handler = DigitsOnly::default();
    send(
        &mut harness,
        &handler,
        UiEvent::Ime(BlitzImeEvent::Preedit("4".into(), None)),
    );
    send(
        &mut harness,
        &handler,
        UiEvent::Ime(BlitzImeEvent::Commit("42".into())),
    );
    assert_eq!(value(&harness), "42");
    send(
        &mut harness,
        &handler,
        UiEvent::Ime(BlitzImeEvent::Commit("x".into())),
    );
    send(&mut harness, &handler, UiEvent::Paste("7".into()));
    send(&mut harness, &handler, UiEvent::Paste("seven".into()));
    assert_eq!(value(&harness), "427");
    let seen: Vec<(String, Option<String>)> = handler
        .0
        .borrow()
        .iter()
        .map(|e| (e.0.clone(), e.1.clone()))
        .collect();
    assert_eq!(
        seen,
        [
            ("insertText".into(), Some("42".into())),
            ("insertText".into(), Some("x".into())),
            ("insertFromPaste".into(), Some("7".into())),
            ("insertFromPaste".into(), Some("seven".into())),
        ]
    );
}

#[test]
fn a_refused_commit_ends_the_composition() {
    let mut harness = field(r#"<input id="f" type="text" value="1">"#);
    let handler = DigitsOnly::default();
    send(
        &mut harness,
        &handler,
        UiEvent::Ime(BlitzImeEvent::Preedit("x".into(), None)),
    );
    send(
        &mut harness,
        &handler,
        UiEvent::Ime(BlitzImeEvent::Commit("x".into())),
    );
    assert_eq!(value(&harness), "1");
    let input = harness.focused().unwrap();
    let doc = harness.base();
    let element = doc.get_node(input).unwrap().element_data().unwrap();
    let editor = &element.text_input_data().unwrap().editor;
    assert_eq!(
        editor.raw_text().to_string(),
        "1",
        "the composed text is gone"
    );
}

/// A Dioxus `onbeforeinput` handler that refuses what is not a digit, as Tally's number
/// fields do.
fn digits_field() -> dioxus_core::prelude::Element {
    use dioxus_core::prelude::*;
    rsx! {
        input {
            id: "f",
            r#type: "text",
            onbeforeinput: move |event: Event<dioxus_html::BeforeInputData>| {
                if event
                    .data()
                    .data()
                    .is_some_and(|text| !text.chars().all(|c| c.is_ascii_digit()))
                {
                    event.prevent_default();
                }
            },
        }
    }
}

#[test]
fn a_dioxus_onbeforeinput_handler_can_refuse_an_edit() {
    let mut harness = Harness::from_component(digits_field);
    harness.click("#f");
    harness.type_text("1a2-3");
    let doc = harness.base();
    let input = doc.query_selector("#f").unwrap().unwrap();
    let element = doc.get_node(input).unwrap().element_data().unwrap();
    assert_eq!(element.text_input_data().unwrap().value(), "123");
}
