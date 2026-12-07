//! `<input type=range>`: a press or drag moves the thumb under the pointer and
//! fires `input`, then `change` on release; the arrow, page and home/end keys
//! step it; and its parts are styled with the pseudo-elements pages write for
//! browsers.

use blitz_test_harness::{Harness, HarnessOptions, key_event, mouse_pointer_event};
use blitz_traits::events::{KeyState, UiEvent};
use keyboard_types::{Key, Modifiers, NamedKey};

/// A 220px wide range input at the page's origin with a 20px thumb: the thumb's center
/// travels from x=10 to x=210, so x = 10 + 2 * value for the default 0 to 100.
fn page(attributes: &str) -> Harness {
    let html = format!(
        "<html><head><style>body {{ margin: 0 }} \
         input {{ appearance: none; display: block; margin: 0; width: 220px; height: 30px }} \
         input::-webkit-slider-thumb {{ width: 20px; height: 20px; background: red }} \
         input::-moz-range-thumb {{ width: 20px; height: 20px; background: blue }} \
         input::-webkit-slider-runnable-track {{ height: 6px }}</style></head>\
         <body><input type=range {attributes}></body></html>"
    );
    Harness::from_html_with(&html, HarnessOptions::default())
}

fn value(harness: &Harness) -> String {
    let node = harness.node("input");
    harness
        .base()
        .get_node(node)
        .unwrap()
        .attr(blitz_dom::local_name!("value"))
        .unwrap_or("")
        .to_string()
}

#[test]
fn a_press_moves_the_thumb_under_the_pointer() {
    let mut harness = page("value=40");
    harness.click_at(160.0, 15.0);
    assert_eq!(value(&harness), "75");
    // Dragged past either end, it stops at the end.
    harness.drag((160.0, 15.0), (500.0, 15.0), 3);
    assert_eq!(value(&harness), "100");
    harness.drag((200.0, 15.0), (-40.0, 15.0), 3);
    assert_eq!(value(&harness), "0");
}

#[test]
fn values_keep_to_the_step_from_min() {
    let mut harness = page("min=10 max=20 step=2.5 value=10");
    // Two thirds of the way: 16.67, which is nearest 17.5 on a step from 10.
    harness.click_at(10.0 + 200.0 * 2.0 / 3.0, 15.0);
    assert_eq!(value(&harness), "17.5");
}

#[test]
fn a_drag_fires_input_as_it_moves_and_change_when_released() {
    let mut harness = page("value=0");
    let events = harness.dispatch_recorded([
        UiEvent::PointerDown(mouse_pointer_event(10.0, 15.0)),
        UiEvent::PointerMove(mouse_pointer_event(60.0, 15.0)),
        UiEvent::PointerMove(mouse_pointer_event(110.0, 15.0)),
        UiEvent::PointerUp(mouse_pointer_event(110.0, 15.0)),
    ]);
    harness.pump();
    assert_eq!(value(&harness), "50");
    let fired: Vec<_> = events
        .iter()
        .filter(|name| matches!(name.as_str(), "input" | "change"))
        .collect();
    assert_eq!(fired, ["input", "input", "change"]);
}

#[test]
fn keys_step_the_focused_input() {
    let mut harness = page("value=50 step=5");
    harness.click_at(110.0, 15.0);
    let mut press = |key: Key| {
        harness.dispatch(UiEvent::KeyDown(key_event(
            key,
            KeyState::Pressed,
            Modifiers::empty(),
        )));
        harness.pump();
        value(&harness)
    };
    assert_eq!(press(Key::Named(NamedKey::ArrowRight)), "55");
    assert_eq!(press(Key::Named(NamedKey::ArrowDown)), "50");
    assert_eq!(press(Key::Named(NamedKey::PageUp)), "60");
    assert_eq!(press(Key::Named(NamedKey::End)), "100");
    assert_eq!(press(Key::Named(NamedKey::Home)), "0");
}

#[test]
fn parts_take_their_size_from_webkit_and_gecko_pseudo_elements() {
    let harness = page("value=25");
    let node = harness.node("input");
    let doc = harness.base();
    let layout = doc.range_layout(node).unwrap();
    assert!(!layout.native);
    assert_eq!((layout.thumb.width, layout.thumb.height), (20.0, 20.0));
    assert_eq!(layout.track.height, 6.0);
    // The Gecko rule comes later, so its color wins where both set one.
    let thumb_color = layout
        .thumb
        .style
        .get_background()
        .background_color
        .resolve_to_absolute(&style::color::AbsoluteColor::BLACK);
    assert!(
        thumb_color.components.2 > thumb_color.components.0,
        "{thumb_color:?}"
    );
    // The thumb is a quarter of its travel along, and the fill reaches its center.
    assert_eq!(layout.thumb.x, 50.0);
    assert_eq!(layout.fill.x + layout.fill.width, 60.0);
}

/// The pixels of a page `width` by 60 CSS pixels, at scale 1, on white.
fn pixels(body: &str, width: u32) -> Vec<u8> {
    let mut harness = Harness::from_html_with(
        &format!("<html><body style=\"margin:0; background:white\">{body}</body></html>"),
        HarnessOptions {
            width,
            height: 60,
            ..Default::default()
        },
    );
    harness.pump();
    let mut doc = harness.base_mut();
    anyrender::render_to_buffer::<anyrender_vello_cpu::VelloCpuImageRenderer, _>(
        |scene| blitz_paint::paint_scene(scene, &mut doc, 1.0, width, 60, 0, 0),
        width,
        60,
    )
}

/// How many pixels are not white.
fn painted(pixels: &[u8]) -> usize {
    pixels
        .chunks(4)
        .filter(|pixel| pixel[..3] != [255, 255, 255])
        .count()
}

#[test]
fn a_range_input_without_a_size_takes_the_browser_default() {
    let harness = Harness::from_html_with(
        "<html><body style=\"margin:0\"><input type=range></body></html>",
        HarnessOptions::default(),
    );
    let rect = harness.layout_rect("input");
    // Chrome: 129 by 16, inside a 2px margin.
    assert!(rect.width >= 100.0 && rect.height >= 12.0, "{rect:?}");
}

#[test]
fn a_native_range_input_paints_its_track_and_thumb() {
    let pixels = pixels(
        "<input type=range value=50 style=\"display:block; margin:10px; width:200px; height:20px\">",
        220,
    );
    assert!(
        painted(&pixels) > 200,
        "{} pixels painted",
        painted(&pixels)
    );
}

#[test]
fn a_styled_range_input_paints_its_parts() {
    let pixels = pixels(
        "<style>input { appearance: none; display: block; margin: 10px; width: 200px; height: 20px } \
         input::-webkit-slider-thumb { width: 20px; height: 20px; background: red } \
         input::-webkit-slider-runnable-track { height: 6px; background: blue }</style>\
         <input type=range value=50>",
        220,
    );
    assert!(
        painted(&pixels) > 200,
        "{} pixels painted",
        painted(&pixels)
    );
}
