//! An atomic inline box keeps its baseline when the inline formatting context it is in is
//! measured (as a flex item's content is) rather than laid out. A box measured without a baseline
//! sits with its bottom edge on the line's baseline, so the font's descent is added below it.
//!
//! NOTE: These tests measure real text so they require a usable font. Without
//! the `system-fonts` feature (enabled by default when testing the whole
//! workspace) text measures 0x0.

use blitz_dom::{DocumentConfig, FontContext};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::shell::{ColorScheme, Viewport};
use std::sync::Arc;

fn layout_doc(html: &str) -> HtmlDocument {
    let mut doc = HtmlDocument::from_html(
        html,
        DocumentConfig {
            viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            font_ctx: Some(FontContext::new()),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    doc
}

fn height(doc: &HtmlDocument, selector: &str) -> f32 {
    let id = doc.query_selector(selector).unwrap().unwrap();
    doc.get_node(id).unwrap().final_layout().size.height
}

const BUTTON_STYLE: &str = "<!doctype html><style>html,body{margin:0;font:16px/normal Arial,sans-serif}
.f{display:inline-flex;align-items:center;box-sizing:border-box;min-height:32px;padding:0 12px;border:0;font:inherit;font-size:14px}</style>";
const BUTTON: &str =
    r#"<button class="f"><span style="display:inline-flex">See all</span></button>"#;

#[test]
fn inline_flex_button_in_flex_item_adds_no_descent() {
    let doc = layout_doc(&format!(
        r#"{BUTTON_STYLE}<div style="display:flex;align-items:center"><h2 style="flex:1;margin:0;font-size:14px">Title</h2>
<div id="end" style="flex:0 0 auto">{BUTTON}</div></div>"#
    ));
    assert_eq!(height(&doc, "#end"), 32.0);
}

#[test]
fn inline_flex_button_in_block_adds_no_descent() {
    // The same content laid out (not measured) by a block container.
    let doc = layout_doc(&format!(r#"{BUTTON_STYLE}<div id="end">{BUTTON}</div>"#));
    assert_eq!(height(&doc, "#end"), 32.0);
}

#[test]
fn text_input_in_flex_item_adds_no_descent() {
    let doc = layout_doc(
        r#"<!doctype html><style>html,body{margin:0;font:16px/normal Arial,sans-serif}</style>
<div style="display:flex;align-items:center"><div id="item" style="flex:1"><input type="text" style="min-height:44px;box-sizing:border-box;width:100%"></div></div>"#,
    );
    assert_eq!(height(&doc, "#item"), 44.0);
}

/// A flex container takes its baseline from its first item, synthesized from that
/// item's bottom border edge if it has none (css-flexbox 8.5); it does not skip
/// ahead to a later item that has one.
#[test]
fn inline_flex_starting_with_an_icon_sits_on_the_icons_bottom_edge() {
    let doc = layout_doc(
        r#"<!doctype html><style>html,body{margin:0;font:15px/1.3 serif}
        .b{display:inline-flex;align-items:center;gap:4px}
        .i{display:inline-flex;flex:none;width:14px;height:14px}</style>
        <div id="icon-first"><span class="b"><span class="i"></span><span>Date</span></span></div>
        <div id="text-first"><span class="b"><span>Date</span><span class="i"></span></span></div>"#,
    );
    // Text first: the button's baseline is its text's. Icon first: the icon is centred
    // in the button, so its bottom edge is lower than the text's baseline and the
    // button is pushed up in its line, which grows.
    let (icon_first, text_first) = (height(&doc, "#icon-first"), height(&doc, "#text-first"));
    assert!(
        icon_first > text_first + 1.0,
        "{icon_first} vs {text_first}"
    );
}
