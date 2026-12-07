//! Atomic inline boxes (e.g. `inline-block`) are aligned in their line by the baseline they
//! export, rather than by their bottom margin edge.
//!
//! NOTE: These tests measure real text so they require a usable font. Without
//! the `system-fonts` feature (enabled by default when testing the whole
//! workspace) text measures 0x0 and the assertions pass vacuously.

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

fn rect(doc: &HtmlDocument, selector: &str) -> (f32, f32) {
    let id = doc.query_selector(selector).unwrap().unwrap();
    let layout = doc.get_node(id).unwrap().final_layout();
    (layout.location.y, layout.size.height)
}

const STYLE: &str = "<style>body { margin: 0; font-size: 20px; line-height: 20px; } span { display: inline-block; }</style>";

#[test]
fn inline_block_aligns_by_text_baseline() {
    let doc = layout_doc(&format!(
        r#"{STYLE}<div><span id="a">X</span><span id="b" style="padding-bottom: 30px">X</span></div>"#
    ));
    let (a_y, _) = rect(&doc, "#a");
    let (b_y, _) = rect(&doc, "#b");
    assert_eq!(a_y, b_y);
}

#[test]
fn inline_block_aligns_by_last_line_baseline() {
    let doc = layout_doc(&format!(
        r#"{STYLE}<div><span id="a">X<br>X</span><span id="b">X</span></div>"#
    ));
    let (a_y, a_height) = rect(&doc, "#a");
    let (b_y, b_height) = rect(&doc, "#b");
    assert_eq!(a_height, 40.0);
    assert_eq!(b_height, 20.0);
    assert_eq!(b_y - a_y, 20.0);
}

#[test]
fn scroll_container_inline_block_aligns_by_bottom_margin_edge() {
    let doc = layout_doc(&format!(
        r#"{STYLE}<div><span id="a">X</span><span id="b" style="overflow: hidden; margin-bottom: 5px">X</span></div>"#
    ));
    let (a_y, a_height) = rect(&doc, "#a");
    let (b_y, b_height) = rect(&doc, "#b");
    // `b`'s bottom margin edge sits on the baseline, which is above `a`'s bottom edge.
    assert!(b_y + b_height + 5.0 < a_y + a_height);
}

#[test]
fn trailing_br_does_not_move_last_baseline() {
    let doc = layout_doc(&format!(
        r#"{STYLE}<div><span id="a">X<br></span><span id="b">X</span></div>"#
    ));
    let (a_y, a_height) = rect(&doc, "#a");
    let (b_y, _) = rect(&doc, "#b");
    assert_eq!(a_height, 20.0);
    assert_eq!(a_y, b_y);
}

/// `#a` is a 20px `overflow: hidden` inline-block, whose baseline is its bottom edge: it
/// shows where the others' baselines are without depending on the font.
const REFERENCE: &str = r#"<span id="a" style="overflow: hidden; height: 20px">X</span>"#;

#[test]
fn an_inline_block_takes_a_scroll_container_childs_bottom_as_its_baseline() {
    // Not the text inside the child, and not the inline-block's own bottom (its padding):
    // the child's bottom edge, 50px down (Chrome).
    let doc = layout_doc(&format!(
        r#"{STYLE}<div>{REFERENCE}<span id="b" style="padding-bottom: 20px"><div style="overflow: hidden; height: 50px">X</div></span></div>"#
    ));
    let (a_y, _) = rect(&doc, "#a");
    let (b_y, _) = rect(&doc, "#b");
    assert_eq!(a_y - b_y, 30.0);
}

#[test]
fn a_scroll_container_childs_bottom_carries_through_a_wrapper() {
    let doc = layout_doc(&format!(
        r#"{STYLE}<div>{REFERENCE}<span id="b"><div style="padding-bottom: 20px"><div style="overflow: hidden; height: 50px">X</div></div></span></div>"#
    ));
    let (a_y, _) = rect(&doc, "#a");
    let (b_y, _) = rect(&doc, "#b");
    assert_eq!(a_y - b_y, 30.0);
}

#[test]
fn a_later_line_after_a_scroll_container_child_gives_the_baseline() {
    let doc = layout_doc(&format!(
        r#"{STYLE}<div>{REFERENCE}<span id="b"><div style="overflow: hidden; height: 50px">X</div><div>X</div><div></div></span></div>"#
    ));
    let (a_y, _) = rect(&doc, "#a");
    let (b_y, _) = rect(&doc, "#b");
    assert!(a_y - b_y > 30.0, "{}", a_y - b_y);
}
