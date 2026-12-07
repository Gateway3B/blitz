//! Stylesheet-driven styling of natively rendered inline SVG
//! (`DocumentConfig::native_svg`): restyles caused by class and custom
//! property changes repaint the shapes, and CSS transitions and animations
//! of SVG paint properties advance with the document clock.

use std::sync::Arc;

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{DocumentConfig, LocalName, QualName, ns};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_paint::paint_scene;
use blitz_traits::shell::{ColorScheme, Viewport};

const W: u32 = 100;
const H: u32 = 100;

const RED: [u8; 3] = [255, 0, 0];
const LIME: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];

fn load(body: &str) -> HtmlDocument {
    let html = format!(r#"<html><body style="margin:0; background:#00f">{body}</body></html>"#);
    let mut doc = HtmlDocument::from_html(
        &html,
        DocumentConfig {
            viewport: Some(Viewport::new(W, H, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider)),
            native_svg: Some(true),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    doc
}

fn render(doc: &mut HtmlDocument) -> Vec<u8> {
    render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| paint_scene(scene, doc.as_mut(), 1.0, W, H, 0, 0),
        W,
        H,
    )
}

fn pixel(buffer: &[u8], x: usize, y: usize) -> [u8; 3] {
    let idx = (y * W as usize + x) * 4;
    [buffer[idx], buffer[idx + 1], buffer[idx + 2]]
}

fn attr(local: &str) -> QualName {
    QualName {
        prefix: None,
        ns: ns!(),
        local: LocalName::from(local),
    }
}

fn set_attr(doc: &mut HtmlDocument, selector: &str, name: &str, value: &str) {
    let id = doc.query_selector(selector).unwrap().unwrap();
    doc.mutate().set_attribute(id, attr(name), value);
}

/// A horizontal line across the middle of a 100x100 svg, 20px thick.
const LINE: &str =
    r#"<svg width="100" height="100"><path id="p" d="M0 50 H100" fill="none"/></svg>"#;

#[test]
fn class_change_on_a_shape_repaints_it() {
    let mut doc = load(
        r#"<style>rect { fill: red } rect.on { fill: lime }</style>
        <svg width="100" height="100"><rect id="r" width="100" height="100"/></svg>"#,
    );
    assert_eq!(pixel(&render(&mut doc), 50, 50), RED);

    set_attr(&mut doc, "#r", "class", "on");
    doc.resolve(0.0);
    assert_eq!(pixel(&render(&mut doc), 50, 50), LIME);

    set_attr(&mut doc, "#r", "class", "");
    doc.resolve(0.0);
    assert_eq!(pixel(&render(&mut doc), 50, 50), RED);
}

#[test]
fn class_change_on_an_html_ancestor_restyles_svg_descendants() {
    // A theme switch: the class is on an HTML element outside the `<svg>`.
    let mut doc = load(
        r#"<style>
          .icon { fill: none; stroke: red; stroke-width: 20 }
          .powered .icon { stroke: lime; stroke-dasharray: 50; stroke-linecap: butt }
        </style>
        <div id="board"><svg width="100" height="100"><path class="icon" d="M0 50 H100"/></svg></div>"#,
    );
    let buffer = render(&mut doc);
    assert_eq!(pixel(&buffer, 25, 50), RED);
    assert_eq!(pixel(&buffer, 75, 50), RED);

    set_attr(&mut doc, "#board", "class", "powered");
    doc.resolve(0.0);
    let buffer = render(&mut doc);
    assert_eq!(pixel(&buffer, 25, 50), LIME);
    assert_eq!(pixel(&buffer, 75, 50), BLUE, "the dash gap shows the page");
}

#[test]
fn custom_property_change_restyles_svg_descendants() {
    let mut doc = load(
        r#"<style>
          #theme { --ink: red; --w: 10 }
          path { stroke: var(--ink); stroke-width: var(--w) }
        </style>
        <div id="theme"><svg width="100" height="100"><path d="M0 50 H100" fill="none"/></svg></div>"#,
    );
    let buffer = render(&mut doc);
    assert_eq!(pixel(&buffer, 50, 50), RED);
    assert_eq!(pixel(&buffer, 50, 30), BLUE);

    set_attr(&mut doc, "#theme", "style", "--ink: lime; --w: 60");
    doc.resolve(0.0);
    let buffer = render(&mut doc);
    assert_eq!(pixel(&buffer, 50, 50), LIME);
    assert_eq!(pixel(&buffer, 50, 30), LIME, "the stroke got wider");
}

#[test]
fn current_color_follows_a_class_change() {
    let mut doc = load(
        r#"<style>#p { color: red } #p.on { color: lime } rect { fill: currentColor }</style>
        <div id="p"><svg width="100" height="100"><rect width="100" height="100"/></svg></div>"#,
    );
    assert_eq!(pixel(&render(&mut doc), 50, 50), RED);
    set_attr(&mut doc, "#p", "class", "on");
    doc.resolve(0.0);
    assert_eq!(pixel(&render(&mut doc), 50, 50), LIME);
}

#[test]
fn display_none_from_a_class_removes_and_restores_a_shape() {
    let mut doc = load(
        r#"<style>.off { display: none }</style>
        <svg width="100" height="100"><g id="g"><rect width="100" height="100" fill="red"/></g></svg>"#,
    );
    assert_eq!(pixel(&render(&mut doc), 50, 50), RED);
    set_attr(&mut doc, "#g", "class", "off");
    doc.resolve(0.0);
    assert_eq!(pixel(&render(&mut doc), 50, 50), BLUE);
    set_attr(&mut doc, "#g", "class", "");
    doc.resolve(0.0);
    assert_eq!(pixel(&render(&mut doc), 50, 50), RED);
}

#[test]
fn stroke_properties_come_from_the_stylesheet() {
    // A short thick segment: square caps reach 40px further on each side.
    let mut doc = load(
        r#"<style>
          path { stroke: lime; stroke-width: 80; stroke-linecap: square; stroke-opacity: 1 }
        </style>
        <svg width="100" height="100"><path d="M40 50 H60" fill="none" stroke="red" stroke-width="1" stroke-opacity="0"/></svg>"#,
    );
    let buffer = render(&mut doc);
    assert_eq!(pixel(&buffer, 50, 50), LIME);
    assert_eq!(pixel(&buffer, 10, 50), LIME, "square cap");
    assert_eq!(pixel(&buffer, 50, 20), LIME, "stroke-width");

    // `stroke-dashoffset` moves the dashes; `fill-opacity` and `opacity` hide paint.
    let mut doc = load(
        r#"<style>
          #p { stroke: lime; stroke-width: 20; stroke-dasharray: 50; stroke-dashoffset: 50 }
          #a { fill-opacity: 0 }
          #b { opacity: 0 }
        </style>
        <svg width="100" height="100">
          <rect id="a" width="100" height="20" fill="red"/>
          <rect id="b" y="80" width="100" height="20" fill="red"/>
          <path id="p" d="M0 50 H100" fill="none"/>
        </svg>"#,
    );
    let buffer = render(&mut doc);
    assert_eq!(pixel(&buffer, 25, 50), BLUE, "the gap comes first");
    assert_eq!(pixel(&buffer, 75, 50), LIME);
    assert_eq!(pixel(&buffer, 50, 10), BLUE, "fill-opacity: 0");
    assert_eq!(pixel(&buffer, 50, 90), BLUE, "opacity: 0");
}

#[test]
fn stroke_dashoffset_animation_advances_with_the_clock() {
    // Dashes of 50 with gaps of 50, moving one whole period every 2s.
    let mut doc = load(&format!(
        r#"<style>
          @keyframes march {{ from {{ stroke-dashoffset: 0 }} to {{ stroke-dashoffset: 100 }} }}
          #p {{ stroke: lime; stroke-width: 20; stroke-dasharray: 50; animation: march 2s linear infinite }}
        </style>{LINE}"#
    ));
    let buffer = render(&mut doc);
    assert_eq!(pixel(&buffer, 25, 50), LIME);
    assert_eq!(pixel(&buffer, 75, 50), BLUE);

    // A quarter of the way: offset 25, dashes over [-25, 25) and [75, 125).
    doc.resolve(0.5);
    let buffer = render(&mut doc);
    assert_eq!(pixel(&buffer, 10, 50), LIME);
    assert_eq!(pixel(&buffer, 50, 50), BLUE);
    assert_eq!(pixel(&buffer, 90, 50), LIME);

    // Half way: offset 50, the dash and the gap have swapped.
    doc.resolve(1.0);
    let buffer = render(&mut doc);
    assert_eq!(pixel(&buffer, 25, 50), BLUE);
    assert_eq!(pixel(&buffer, 75, 50), LIME);
}

#[test]
fn fill_transition_runs_after_a_class_change() {
    let mut doc = load(
        r#"<style>
          rect { fill: rgb(255, 0, 0); transition: fill 1s linear }
          rect.on { fill: rgb(0, 255, 0) }
        </style>
        <svg width="100" height="100"><rect id="r" width="100" height="100"/></svg>"#,
    );
    assert_eq!(pixel(&render(&mut doc), 50, 50), RED);

    set_attr(&mut doc, "#r", "class", "on");
    doc.resolve(1.0);
    doc.resolve(1.5);
    let [r, g, b] = pixel(&render(&mut doc), 50, 50);
    assert!(
        (60..=200).contains(&r) && (60..=200).contains(&g) && b == 0,
        "half way through the transition, got {:?}",
        [r, g, b]
    );

    doc.resolve(3.0);
    assert_eq!(pixel(&render(&mut doc), 50, 50), LIME);
}

#[test]
fn stroke_dashoffset_transition_runs_after_a_class_change() {
    let mut doc = load(&format!(
        r#"<style>
          #p {{ stroke: lime; stroke-width: 20; stroke-dasharray: 50; stroke-dashoffset: 0; transition: stroke-dashoffset 1s linear }}
          #p.on {{ stroke-dashoffset: 50 }}
        </style>{LINE}"#
    ));
    let buffer = render(&mut doc);
    assert_eq!(pixel(&buffer, 25, 50), LIME);
    assert_eq!(pixel(&buffer, 75, 50), BLUE);

    set_attr(&mut doc, "#p", "class", "on");
    doc.resolve(1.0);
    doc.resolve(1.5);
    // Offset 25: dashes over [-25, 25) and [75, 125).
    let buffer = render(&mut doc);
    assert_eq!(pixel(&buffer, 10, 50), LIME);
    assert_eq!(pixel(&buffer, 50, 50), BLUE);
    assert_eq!(pixel(&buffer, 90, 50), LIME);

    doc.resolve(3.0);
    let buffer = render(&mut doc);
    assert_eq!(pixel(&buffer, 25, 50), BLUE);
    assert_eq!(pixel(&buffer, 75, 50), LIME);
}
