//! Legacy `-webkit-line-clamp`: with `display: -webkit-box; -webkit-box-orient: vertical`
//! a box with more than N lines is N lines tall and its last visible line ends with an
//! ellipsis. The later lines stay in the layout and are clipped by `overflow: hidden`.

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::DocumentConfig;
use blitz_dom::text_overflow::{Cut, resolve};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_paint::paint_scene;
use blitz_traits::shell::{ColorScheme, Viewport};
use std::sync::Arc;

const W: usize = 200;
const H: usize = 160;

const RECIPE: &str = "display: -webkit-box; -webkit-box-orient: vertical; overflow: hidden;";

/// One five-letter word per 20px line in a 100px box of 20px monospace (11px letters).
const SHORT_LINES: &str = "aaaaa bbbbb ccccc ddddd eeeee fffff";
/// One nine-letter word per line: the ellipsis does not fit after it.
const FULL_LINES: &str = "aaaaaaaaa bbbbbbbbb ccccccccc ddddddddd eeeeeeeee";

fn document(style: &str, content: &str) -> HtmlDocument {
    let html = format!(
        r#"<html><body style="margin:0; background:#fff; color:#000">
            <div id="box" style="width:100px; font:20px/20px monospace; {style}">{content}</div>
        </body></html>"#
    );
    let mut doc = HtmlDocument::from_html(
        &html,
        DocumentConfig {
            viewport: Some(Viewport::new(W as u32, H as u32, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    doc
}

fn box_height(doc: &HtmlDocument) -> f32 {
    let id = doc.query_selector("#box").unwrap().expect("#box");
    doc.get_node(id).unwrap().final_layout().size.height
}

/// The cut of line `index` of `#box`, the marker's advance and where the line's content
/// ends, or `None` if the line has no marker.
fn line_cut(doc: &HtmlDocument, index: usize) -> Option<(Cut, f32, f32)> {
    let id = doc.query_selector("#box").unwrap().expect("#box");
    let node = doc.get_node(id).unwrap();
    let text_layout = node.element_data()?.inline_layout_data.as_ref()?;
    let overflow = text_layout.overflow.as_deref()?;
    let truncated = overflow.line(index)?;
    let line = text_layout.layout.get(index)?;
    let cut = resolve(overflow, &text_layout.layout, truncated, &line, 0.0)?;
    Some((cut, overflow.marker.advance, truncated.end))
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

#[test]
fn a_clamped_box_is_as_tall_as_its_first_lines() {
    let doc = document("", SHORT_LINES);
    assert_eq!(box_height(&doc), 120.0, "six lines without the clamp");

    let doc = document(&format!("{RECIPE} -webkit-line-clamp: 3"), SHORT_LINES);
    assert_eq!(box_height(&doc), 60.0);

    let doc = document(&format!("{RECIPE} -webkit-line-clamp: 1"), SHORT_LINES);
    assert_eq!(box_height(&doc), 20.0);

    // Padding and borders are added to the clamped content height.
    let doc = document(
        &format!("{RECIPE} -webkit-line-clamp: 2; padding: 5px; border: 1px solid"),
        SHORT_LINES,
    );
    assert_eq!(box_height(&doc), 52.0);
}

#[test]
fn a_box_with_no_more_lines_than_the_clamp_is_untouched() {
    let doc = document(&format!("{RECIPE} -webkit-line-clamp: 6"), SHORT_LINES);
    assert_eq!(box_height(&doc), 120.0);
    assert!(
        line_cut(&doc, 5).is_none(),
        "no ellipsis when nothing is hidden"
    );

    let doc = document(&format!("{RECIPE} -webkit-line-clamp: 9"), SHORT_LINES);
    assert_eq!(box_height(&doc), 120.0);

    let doc = document(&format!("{RECIPE} -webkit-line-clamp: none"), SHORT_LINES);
    assert_eq!(box_height(&doc), 120.0);
}

#[test]
fn the_property_does_nothing_outside_the_webkit_box_recipe() {
    // Not a `-webkit-box`.
    let doc = document("overflow: hidden; -webkit-line-clamp: 3", SHORT_LINES);
    assert_eq!(box_height(&doc), 120.0);
    assert!(line_cut(&doc, 2).is_none());

    // A horizontal `-webkit-box`.
    let doc = document(
        "display: -webkit-box; overflow: hidden; -webkit-line-clamp: 3",
        SHORT_LINES,
    );
    assert_eq!(box_height(&doc), 120.0);
    assert!(line_cut(&doc, 2).is_none());
}

#[test]
fn the_last_visible_line_ends_with_an_ellipsis() {
    let doc = document(&format!("{RECIPE} -webkit-line-clamp: 3"), SHORT_LINES);
    assert!(line_cut(&doc, 0).is_none());
    assert!(line_cut(&doc, 1).is_none());
    assert!(line_cut(&doc, 3).is_none());

    // The word fits with room to spare: nothing is cut and the marker follows it, with
    // no gap for the space the line was broken at.
    let (cut, advance, end) = line_cut(&doc, 2).expect("the third line has a marker");
    assert!(advance > 0.0);
    assert!((cut.cut_x - end).abs() < 0.01, "{cut:?} ends at {end}");
    assert_eq!(cut.marker_x, cut.cut_x);
    assert!((50.0..60.0).contains(&end), "five 11px letters, got {end}");
}

#[test]
fn the_last_visible_line_is_cut_to_make_room_for_the_ellipsis() {
    let doc = document(&format!("{RECIPE} -webkit-line-clamp: 2"), FULL_LINES);
    let (cut, advance, end) = line_cut(&doc, 1).expect("the second line has a marker");
    assert!(
        cut.cut_x < end - 1.0,
        "a letter is cut: {cut:?}, content ends at {end}"
    );
    assert!(cut.cut_x > 0.0, "but not the whole line");
    assert!(
        cut.marker_x + advance <= 100.5,
        "the marker ends inside the 100px box, got {cut:?} + {advance}"
    );
}

#[test]
fn the_ellipsis_is_painted_and_later_lines_are_not() {
    let mut clamped = document(&format!("{RECIPE} -webkit-line-clamp: 3"), SHORT_LINES);
    let clamped = render(&mut clamped);
    // The same box cut to three lines by its height, which has no ellipsis.
    let mut plain = document("height: 60px; overflow: hidden", SHORT_LINES);
    let plain = render(&mut plain);

    assert_eq!(
        ink(&clamped, 0..W, 60..H),
        0,
        "nothing below the third line"
    );
    assert_eq!(
        ink(&clamped, 0..W, 0..40),
        ink(&plain, 0..W, 0..40),
        "the first two lines are untouched"
    );
    assert_eq!(
        ink(&clamped, 0..55, 40..60),
        ink(&plain, 0..55, 40..60),
        "so is the word on the third line"
    );
    assert!(ink(&plain, 56..100, 40..60) == 0);
    assert!(
        ink(&clamped, 56..100, 40..60) > 0,
        "the ellipsis follows the word"
    );
}

#[test]
fn changing_the_clamp_relayouts_the_box() {
    let mut doc = document(&format!("{RECIPE} -webkit-line-clamp: 3"), SHORT_LINES);
    let id = doc.query_selector("#box").unwrap().unwrap();

    doc.mutate()
        .set_style_property(id, "-webkit-line-clamp", "2");
    doc.resolve(0.0);
    assert_eq!(box_height(&doc), 40.0);
    assert!(line_cut(&doc, 1).is_some());
    assert!(line_cut(&doc, 2).is_none());

    doc.mutate()
        .set_style_property(id, "-webkit-line-clamp", "none");
    doc.resolve(0.0);
    assert_eq!(box_height(&doc), 120.0);
    assert!(line_cut(&doc, 1).is_none());
}
