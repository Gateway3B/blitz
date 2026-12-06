//! At a scale factor that is not a whole number, boxes land on device pixels and scrolled
//! content is drawn at whole device pixels, so thin borders are drawn the same on every row
//! and at every scroll position.

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{BaseDocument, DocumentConfig, ScrollBehavior};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_paint::paint_scene;
use blitz_traits::shell::{ColorScheme, Viewport};
use std::sync::Arc;

const SCALE: f32 = 1.5;
const WIDTH: u32 = 300;
const HEIGHT: u32 = 600;

/// Thirty rows of a height that is not a whole CSS pixel, each with a 1px bottom border, in a
/// scroll container.
fn rows() -> HtmlDocument {
    let rows = "<div class=row></div>".repeat(30);
    let html = format!(
        r#"<!DOCTYPE html><html><head><style>
            body {{ margin: 0; background: white }}
            #list {{ height: 400px; overflow-y: auto }}
            .row {{ height: 41.6px; border-bottom: 1px solid black }}
        </style></head><body><div id="list">{rows}</div></body></html>"#
    );
    let mut doc = HtmlDocument::from_html(
        &html,
        DocumentConfig {
            viewport: Some(Viewport::new(WIDTH, HEIGHT, SCALE, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    doc
}

/// Each separator as (first device row, rows, darkness), down the middle column.
fn separators(doc: &mut BaseDocument) -> Vec<(u32, u32, u8)> {
    let buffer = render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| paint_scene(scene, doc, SCALE as f64, WIDTH, HEIGHT, 0, 0),
        WIDTH,
        HEIGHT,
    );
    let x = WIDTH / 2;
    let darkness = |y: u32| 255 - buffer[((y * WIDTH + x) * 4) as usize];
    let mut lines = Vec::new();
    let mut y = 0;
    // The list is 400 CSS px, 600 device px, tall: the whole buffer.
    while y < HEIGHT {
        if darkness(y) > 8 {
            let top = y;
            let mut darkest = 0;
            while y < HEIGHT && darkness(y) > 8 {
                darkest = darkest.max(darkness(y));
                y += 1;
            }
            lines.push((top, y - top, darkest));
        }
        y += 1;
    }
    lines
}

#[test]
fn every_thin_border_is_one_device_pixel() {
    let mut doc = rows();
    // Every row's border is one device pixel, whatever fraction of a CSS pixel its row starts at.
    let rows = doc.query_selector_all(".row").unwrap();
    for row in rows {
        let layout = doc.get_node(row).unwrap().final_layout();
        assert!(
            (layout.border.bottom * SCALE - 1.0).abs() < 1e-3,
            "a border of {} CSS px ({} device px)",
            layout.border.bottom,
            layout.border.bottom * SCALE
        );
        let y = layout.location.y * SCALE;
        assert!(
            (y - y.round()).abs() < 1e-3,
            "a row at {y} device px, between pixels"
        );
    }
    let lines = separators(&mut doc);
    assert!(lines.len() >= 9, "{lines:?}");
    for &(_, rows, darkness) in &lines {
        assert_eq!(
            (rows, darkness),
            (1, 255),
            "a separator drawn blurred or faint: {lines:?}"
        );
    }
}

#[test]
fn scrolled_content_is_drawn_at_whole_device_pixels() {
    let mut doc = rows();
    let list = doc.query_selector("#list").unwrap().unwrap();
    for tenth in 0..15 {
        let offset = 100.0 + f64::from(tenth) / 10.0;
        doc.scroll_to(list, 0.0, offset, ScrollBehavior::Instant);
        doc.resolve(0.0);
        let lines = separators(&mut doc);
        for &(_, rows, darkness) in &lines {
            assert_eq!(
                (rows, darkness),
                (1, 255),
                "at a scroll offset of {offset}, a separator drawn blurred or faint: {lines:?}"
            );
        }
    }
}
