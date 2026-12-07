//! The keyboard scrolls what nothing focused takes keys for: arrows by a line, Page Up /
//! Page Down and Space by most of the scrollport, Home and End to the ends.

use blitz_test_harness::{Harness, HarnessOptions, key_event};
use blitz_traits::events::{KeyState, UiEvent};
use keyboard_types::{Key, Modifiers, NamedKey};

fn page(body: &str) -> Harness {
    Harness::from_html_with(
        &format!(r#"<html><body style="margin:0">{body}</body></html>"#),
        HarnessOptions {
            width: 400,
            height: 400,
            ..Default::default()
        },
    )
}

fn press(harness: &mut Harness, key: Key, modifiers: Modifiers) {
    harness.dispatch(UiEvent::KeyDown(key_event(
        key.clone(),
        KeyState::Pressed,
        modifiers,
    )));
    harness.dispatch(UiEvent::KeyUp(key_event(
        key,
        KeyState::Released,
        modifiers,
    )));
}

fn viewport_y(harness: &Harness) -> f64 {
    harness.base().viewport_scroll().y
}

const TALL: &str = r#"<div style="height:3000px"></div><input id="field">"#;

#[test]
fn page_keys_and_space_scroll_the_viewport_by_most_of_it() {
    let mut harness = page(TALL);
    press(
        &mut harness,
        Key::Named(NamedKey::PageDown),
        Modifiers::empty(),
    );
    assert_eq!(viewport_y(&harness), 350.0);
    press(&mut harness, Key::Character(" ".into()), Modifiers::empty());
    assert_eq!(viewport_y(&harness), 700.0);
    press(&mut harness, Key::Character(" ".into()), Modifiers::SHIFT);
    assert_eq!(viewport_y(&harness), 350.0);
    press(
        &mut harness,
        Key::Named(NamedKey::ArrowDown),
        Modifiers::empty(),
    );
    assert_eq!(viewport_y(&harness), 390.0);
}

#[test]
fn home_and_end_go_to_the_ends() {
    let mut harness = page(TALL);
    press(&mut harness, Key::Named(NamedKey::End), Modifiers::empty());
    let end = viewport_y(&harness);
    assert!(end > 2500.0, "{end}");
    press(&mut harness, Key::Named(NamedKey::Home), Modifiers::empty());
    assert_eq!(viewport_y(&harness), 0.0);
}

#[test]
fn a_focused_text_field_keeps_its_keys() {
    let mut harness = page(TALL);
    let field = harness.node("#field");
    harness.base_mut().set_focus_to(field);
    press(
        &mut harness,
        Key::Named(NamedKey::PageDown),
        Modifiers::empty(),
    );
    press(&mut harness, Key::Character(" ".into()), Modifiers::empty());
    let y = viewport_y(&harness);
    // Focusing scrolls the field into view; the keys add nothing to that.
    press(
        &mut harness,
        Key::Named(NamedKey::ArrowDown),
        Modifiers::empty(),
    );
    assert_eq!(viewport_y(&harness), y);
}

#[test]
fn the_scroller_under_the_pointer_scrolls_and_snaps() {
    let items: String = (0..30)
        .map(|i| format!(r#"<div style="height:36px; scroll-snap-align:start">{i}</div>"#))
        .collect();
    let mut harness = page(&format!(
        r#"<div id="list" style="height:180px; overflow-y:auto; scroll-snap-type:y mandatory">{items}</div>"#
    ));
    let list = harness.node("#list");
    harness.move_mouse_to(100.0, 90.0);
    press(
        &mut harness,
        Key::Named(NamedKey::ArrowDown),
        Modifiers::empty(),
    );
    let offset = |h: &Harness| h.base().get_node(list).unwrap().scroll_offset().y;
    assert_eq!(offset(&harness), 40.0);
    // Once still, it settles on the nearest row.
    for _ in 0..100 {
        let now = harness.base().clock_ms();
        harness.base_mut().set_clock_ms(Some(now + 8.0));
        harness.tick(0.008);
    }
    assert_eq!(offset(&harness), 36.0);
}
