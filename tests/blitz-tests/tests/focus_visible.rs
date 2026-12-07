//! `:focus-visible` matches as browsers match it: after the keyboard moved the
//! focus, or on a focused field that takes typed text, but not on a button or
//! slider a pointer pressed. Focus a script moves follows the input that came
//! before it (Selectors 4's heuristics, as Chrome and Firefox do): after a
//! pointer press it shows a ring only if the element it left had one; after
//! the keyboard, or before any input, it does.

use blitz_test_harness::{Harness, HarnessOptions, key_event};
use blitz_traits::events::{KeyState, UiEvent};
use keyboard_types::{Key, Modifiers, NamedKey};

fn page() -> Harness {
    Harness::from_html_with(
        "<html><head><style>body { margin: 0 } input { display: block; margin: 0 }</style></head>\
         <body><input id=range type=range style='width: 100px; height: 20px'>\
         <input id=text style='width: 100px; height: 20px'>\
         <button id=button style='display: block; width: 100px; height: 20px'>Open</button></body></html>",
        HarnessOptions::default(),
    )
}

fn matches(harness: &Harness, selector: &str) -> bool {
    harness.query(selector).is_some()
}

#[test]
fn a_pointer_press_shows_no_ring_on_a_slider() {
    let mut harness = page();
    harness.click_at(50.0, 10.0);
    assert!(matches(&harness, "#range:focus"));
    assert!(!matches(&harness, "#range:focus-visible"));
}

#[test]
fn a_pointer_press_shows_the_ring_on_a_text_field() {
    let mut harness = page();
    harness.click_at(50.0, 30.0);
    assert!(matches(&harness, "#text:focus-visible"));
}

#[test]
fn the_keyboard_shows_the_ring() {
    let mut harness = page();
    harness.click_at(50.0, 30.0);
    // Shift+Tab back to the slider.
    harness.dispatch(UiEvent::KeyDown(key_event(
        Key::Named(NamedKey::Tab),
        KeyState::Pressed,
        Modifiers::SHIFT,
    )));
    harness.pump();
    assert!(matches(&harness, "#range:focus-visible"));
}

fn focus_from_script(harness: &mut Harness, selector: &str) {
    let node = harness.node(selector);
    harness.base_mut().set_focus_to(node);
    harness.pump();
}

#[test]
fn script_focus_before_any_input_shows_the_ring() {
    let mut harness = page();
    focus_from_script(&mut harness, "#button");
    assert!(matches(&harness, "#button:focus-visible"));
}

#[test]
fn script_focus_after_a_pointer_press_shows_no_ring() {
    // A tap on a button opens a sheet, which moves the focus into itself.
    let mut harness = page();
    harness.click_at(50.0, 50.0);
    assert!(matches(&harness, "#button:focus"));
    focus_from_script(&mut harness, "#range");
    assert!(matches(&harness, "#range:focus"));
    assert!(!matches(&harness, "#range:focus-visible"));
}

#[test]
fn script_focus_from_a_ringed_field_keeps_the_ring() {
    let mut harness = page();
    harness.click_at(50.0, 30.0);
    focus_from_script(&mut harness, "#button");
    assert!(matches(&harness, "#button:focus-visible"));
}

#[test]
fn script_focus_after_the_keyboard_shows_the_ring() {
    let mut harness = page();
    harness.click_at(50.0, 50.0);
    harness.dispatch(UiEvent::KeyDown(key_event(
        Key::Named(NamedKey::Escape),
        KeyState::Pressed,
        Modifiers::empty(),
    )));
    harness.pump();
    focus_from_script(&mut harness, "#range");
    assert!(matches(&harness, "#range:focus-visible"));
}
