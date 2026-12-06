//! `text-overflow: ellipsis`: a line that ends outside a box which clips its inline
//! overflow is cut at a cluster boundary and ends with the marker. Layout is unaffected.

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::text_overflow::{Cut, resolve};
use blitz_dom::{DocumentConfig, ScrollBehavior};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_paint::paint_scene;
use blitz_traits::shell::{ColorScheme, Viewport};
use std::sync::Arc;

const W: usize = 200;
const H: usize = 40;

fn document(html: &str) -> HtmlDocument {
    let mut doc = HtmlDocument::from_html(
        html,
        DocumentConfig {
            viewport: Some(Viewport::new(W as u32, H as u32, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    doc
}

fn page(style: &str, content: &str) -> String {
    format!(
        r#"<html><body style="margin:0; background:#fff; color:#000">
            <div id="box" style="width:100px; height:40px; font:20px/40px monospace; white-space:nowrap; {style}">{content}</div>
        </body></html>"#
    )
}

/// The cut of the first line of `#box` at its current scroll position, with the marker's
/// advance (CSS px, at scale 1).
fn first_line_cut(doc: &HtmlDocument) -> Option<(Cut, f32)> {
    let id = doc.query_selector("#box").unwrap().expect("#box");
    let node = doc.get_node(id).unwrap();
    let text_layout = node.element_data()?.inline_layout_data.as_ref()?;
    let overflow = text_layout.overflow.as_deref()?;
    let truncated = overflow.line(0)?;
    let line = text_layout.layout.get(0)?;
    let scroll_x = node.scroll_offset().x as f32;
    let cut = resolve(overflow, &text_layout.layout, truncated, &line, scroll_x)?;
    Some((cut, overflow.marker.advance))
}

fn render(doc: &mut HtmlDocument) -> Vec<u8> {
    render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| paint_scene(scene, doc, 1.0, W as u32, H as u32, 0, 0),
        W as u32,
        H as u32,
    )
}

/// The number of dark pixels in a rectangle of the rendered page.
fn ink(buffer: &[u8], x: std::ops::Range<usize>, y: std::ops::Range<usize>) -> usize {
    y.flat_map(|y| x.clone().map(move |x| (x, y)))
        .filter(|(x, y)| {
            let i = (y * W + x) * 4;
            buffer[i] < 128 && buffer[i + 1] < 128 && buffer[i + 2] < 128
        })
        .count()
}

const LONG: &str = "MMMMMMMMMMMMMMMMMMMM";

#[test]
fn ellipsis_cuts_the_line_inside_the_box() {
    let doc = document(&page("overflow:hidden; text-overflow:ellipsis", LONG));
    let (cut, advance) = first_line_cut(&doc).expect("the overflowing line is truncated");
    assert!(advance > 0.0);
    assert!(cut.cut_x > 0.0, "at least one character is kept");
    assert!(
        cut.marker_x + advance <= 100.5,
        "the marker ends inside the 100px box, got {cut:?} + {advance}"
    );

    // Layout is untouched: the content still overflows the box.
    let id = doc.query_selector("#box").unwrap().unwrap();
    let layout = doc.get_node(id).unwrap().final_layout();
    assert_eq!(layout.size.width, 100.0);
    assert!(layout.scroll_width() > 100.0);
}

#[test]
fn no_marker_without_ellipsis_clipping_or_overflow() {
    for (style, content) in [
        // `text-overflow: clip` is the initial value.
        ("overflow:hidden", LONG),
        ("overflow:hidden; text-overflow:clip", LONG),
        // The box does not clip its inline overflow.
        ("text-overflow:ellipsis", LONG),
        // The line fits.
        ("overflow:hidden; text-overflow:ellipsis", "MMM"),
    ] {
        let doc = document(&page(style, content));
        assert!(first_line_cut(&doc).is_none(), "{style:?} / {content:?}");
    }
}

#[test]
fn ellipsis_applies_to_an_anonymous_block_of_the_clipping_box() {
    // The text is wrapped in an anonymous block next to the block-level sibling; the
    // property comes from the element that clips it.
    let doc = document(&page(
        "overflow:hidden; text-overflow:ellipsis",
        &format!("{LONG}<div></div>"),
    ));
    let box_id = doc.query_selector("#box").unwrap().unwrap();
    let truncated = doc
        .get_node(box_id)
        .unwrap()
        .layout_children
        .borrow()
        .iter()
        .flatten()
        .filter_map(|id| doc.get_node(*id))
        .any(|child| {
            child
                .element_data()
                .and_then(|el| el.inline_layout_data.as_ref())
                .is_some_and(|text| text.overflow.is_some())
        });
    assert!(truncated);
}

#[test]
fn paints_the_marker_and_nothing_past_the_cut() {
    let mut clipped = document(&page("overflow:hidden", LONG));
    let mut ellipsed = document(&page("overflow:hidden; text-overflow:ellipsis", LONG));
    let (cut, advance) = first_line_cut(&ellipsed).unwrap();
    let marker = (cut.marker_x.ceil() as usize + 1)..((cut.marker_x + advance) as usize);

    let clipped = render(&mut clipped);
    let ellipsed = render(&mut ellipsed);

    // The capitals run from the baseline up; the dots of the ellipsis sit on the baseline.
    // Rows 8..18 are well above the dots and inside the capitals.
    assert!(ink(&clipped, marker.clone(), 8..18) > 0, "clip shows text");
    assert_eq!(
        ink(&ellipsed, marker.clone(), 8..18),
        0,
        "no text where the marker is"
    );
    assert!(
        ink(&ellipsed, marker.clone(), 18..36) > 0,
        "the marker is painted"
    );
    // Nothing is painted outside the box either way.
    assert_eq!(ink(&ellipsed, 100..W, 0..H), 0);
    assert_eq!(ink(&clipped, 100..W, 0..H), 0);
    // The kept text is the same in both.
    let kept = 0..(cut.cut_x as usize);
    assert_eq!(
        ink(&ellipsed, kept.clone(), 0..H),
        ink(&clipped, kept, 0..H)
    );
}

#[test]
fn scrolling_to_the_end_removes_the_marker() {
    let mut doc = document(&page("overflow:hidden; text-overflow:ellipsis", LONG));
    let id = doc.query_selector("#box").unwrap().unwrap();
    assert!(first_line_cut(&doc).is_some());

    // Part way: the marker follows the scrolled view.
    doc.scroll_by(id, 30.0, 0.0, ScrollBehavior::Instant);
    assert_eq!(doc.get_node(id).unwrap().scroll_offset().x, 30.0);
    let (cut, advance) = first_line_cut(&doc).expect("still truncated");
    assert!(cut.marker_x + advance <= 130.5 && cut.marker_x >= 100.0);
    let buffer = render(&mut doc);
    let marker_on_screen = (cut.marker_x - 30.0).ceil() as usize + 1;
    assert_eq!(
        ink(&buffer, marker_on_screen..100, 8..18),
        0,
        "the scrolled text is cut where the marker is drawn"
    );
    assert!(ink(&buffer, marker_on_screen..100, 18..36) > 0);

    // The end of the content is in view: nothing is cut.
    doc.scroll_by(id, 10000.0, 0.0, ScrollBehavior::Instant);
    assert!(first_line_cut(&doc).is_none());
}
