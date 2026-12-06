//! An empty text control paints its `placeholder` attribute in the `::placeholder` style. The
//! placeholder is not part of the value: it is never masked, and it takes no part in sizing.

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::node::PlaceholderText;
use blitz_dom::{QualName, local_name, ns};
use blitz_paint::paint_scene;
use blitz_test_harness::{Harness, HarnessOptions};
use keyboard_types::{Key, NamedKey};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 40;
const FIELD: &str = "display:block; width:300px; height:40px; margin:0; padding:0 8px; border:0; \
                     outline:0; font:20px sans-serif; background:white";

fn page(styles: &str, body: &str) -> Harness {
    Harness::from_html_with(
        &format!(
            "<html><head><style>{styles}</style></head>\
             <body style='margin:0; background:white'>{body}</body></html>"
        ),
        HarnessOptions {
            width: WIDTH,
            height: HEIGHT,
            ..Default::default()
        },
    )
}

fn pixels(styles: &str, body: &str) -> Vec<u8> {
    let mut harness = page(styles, body);
    let mut doc = harness.base_mut();
    render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| paint_scene(scene, &mut doc, 1.0, WIDTH, HEIGHT, 0, 0),
        WIDTH,
        HEIGHT,
    )
}

fn has_pixel(pixels: &[u8], matches: impl Fn([u8; 3]) -> bool) -> bool {
    pixels
        .chunks(4)
        .any(|pixel| matches([pixel[0], pixel[1], pixel[2]]))
}

/// Reads the placeholder of the first text control on the page.
fn placeholder<T>(harness: &Harness, read: impl Fn(&PlaceholderText) -> T) -> Option<T> {
    let doc = harness.base();
    let element = doc
        .get_node(harness.node("input, textarea"))?
        .element_data()?;
    element.text_input_data()?.placeholder.as_deref().map(read)
}

fn color(harness: &Harness) -> Option<[u8; 3]> {
    placeholder(harness, |placeholder| {
        let [r, g, b, _] = placeholder
            .color
            .to_color_space(style::color::ColorSpace::Srgb)
            .raw_components()
            .map(|c| (c * 255.0).round() as u8);
        [r, g, b]
    })
}

/// Whether the first text control on the page is showing its placeholder.
fn is_shown(harness: &Harness) -> bool {
    let doc = harness.base();
    let node = doc.get_node(harness.node("input, textarea")).unwrap();
    let input = node.element_data().unwrap().text_input_data().unwrap();
    input.shown_placeholder().is_some()
}

#[test]
fn empty_input_paints_its_placeholder_in_the_ua_colour() {
    let input = format!("<input placeholder='Your email address' style='{FIELD}'>");
    assert_eq!(color(&page("", &input)), Some([0x75, 0x75, 0x75]));
    let grey = |[r, g, b]: [u8; 3]| r == g && g == b && (100..=140).contains(&r);
    assert!(has_pixel(&pixels("", &input), grey), "nothing grey painted");
}

#[test]
fn placeholder_pseudo_element_sets_the_colour() {
    let styles = "input::placeholder { color: rgb(255, 0, 0) }";
    let input = format!("<input placeholder='Your email address' style='{FIELD}'>");
    assert_eq!(color(&page(styles, &input)), Some([255, 0, 0]));
    assert!(has_pixel(&pixels(styles, &input), |rgb| rgb == [255, 0, 0]));
}

#[test]
fn input_with_a_value_does_not_paint_its_placeholder() {
    let with = pixels(
        "",
        &format!("<input value='a' placeholder='Your email address' style='{FIELD}'>"),
    );
    let without = pixels("", &format!("<input value='a' style='{FIELD}'>"));
    assert!(with == without);
}

#[test]
fn password_placeholder_is_not_masked() {
    let text = page("", "<input type=password placeholder='Password'>");
    assert_eq!(
        placeholder(&text, |p| p.text().to_string()).as_deref(),
        Some("Password")
    );

    let password = pixels(
        "",
        &format!("<input type=password placeholder='Password' style='{FIELD}'>"),
    );
    let plain = pixels(
        "",
        &format!("<input placeholder='Password' style='{FIELD}'>"),
    );
    let empty = pixels("", &format!("<input type=password style='{FIELD}'>"));
    assert!(password == plain, "the placeholder is painted as written");
    assert!(password != empty, "the placeholder is painted");
}

#[test]
fn placeholder_does_not_change_the_height_or_the_baseline() {
    let harness = page(
        "input { font: 20px sans-serif }",
        "<div style='display:flex; align-items:baseline'>
             <input id=filled value='Text' style='width:80px'>
             <input id=hint placeholder='Text' style='width:80px'>
             <input id=empty style='width:80px'>
         </div>",
    );
    let filled = harness.layout_rect("#filled");
    assert!(filled.height > 20.0);
    for selector in ["#hint", "#empty"] {
        let rect = harness.layout_rect(selector);
        assert_eq!((rect.y, rect.height), (filled.y, filled.height));
    }
}

#[test]
fn typing_hides_the_placeholder_and_clearing_shows_it_again() {
    let mut harness = page("", "<input autofocus placeholder='Name'>");
    assert!(is_shown(&harness));
    harness.type_text("a");
    assert!(!is_shown(&harness));
    harness.press(Key::Named(NamedKey::Backspace));
    assert!(is_shown(&harness));
}

#[test]
fn changing_the_attribute_lays_the_placeholder_out_again() {
    let mut harness = page("", "<input placeholder='Name'>");
    let input = harness.node("input");
    let name = || QualName::new(None, ns!(), local_name!("placeholder"));
    let text = |harness: &Harness| placeholder(harness, |p| (p.text().to_string(), p.layout.len()));

    assert_eq!(text(&harness), Some(("Name".into(), 1)));
    harness
        .base_mut()
        .mutate()
        .set_attribute(input, name(), "Full name");
    harness.pump();
    assert_eq!(text(&harness), Some(("Full name".into(), 1)));
    harness.base_mut().mutate().clear_attribute(input, name());
    harness.pump();
    assert_eq!(text(&harness), None);
}

#[test]
fn textarea_keeps_placeholder_line_breaks_and_input_strips_them() {
    let lines = |body: &str| placeholder(&page("", body), |p| p.layout.len());
    let text = "first&#10;second";
    assert_eq!(
        lines(&format!("<textarea placeholder='{text}'></textarea>")),
        Some(2)
    );
    assert_eq!(lines(&format!("<input placeholder='{text}'>")), Some(1));
}

#[test]
fn textarea_placeholder_wraps_at_the_content_width() {
    let harness = page(
        "",
        "<textarea placeholder='one two three four five six seven eight' \
         style='width:120px; padding:0; border:0; font:20px sans-serif'></textarea>",
    );
    let (lines, width) = placeholder(&harness, |p| (p.layout.len(), p.layout.width())).unwrap();
    assert!(lines > 1, "the placeholder stayed on one line");
    assert!(width <= 120.0, "the placeholder is {width}px wide");
}

#[test]
fn input_without_a_placeholder_has_none() {
    assert_eq!(color(&page("", "<input>")), None);
    assert_eq!(color(&page("", "<input placeholder=''>")), None);
}
