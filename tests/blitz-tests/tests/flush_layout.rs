//! `flush_layout` brings layout up to date between frames without moving the
//! animation clock.

use blitz_dom::DocumentConfig;
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::shell::{ColorScheme, Viewport};
use std::sync::Arc;

fn document(html: &str) -> HtmlDocument {
    HtmlDocument::from_html(
        html,
        DocumentConfig {
            viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            ..Default::default()
        },
    )
}

#[test]
fn a_style_change_is_measurable_after_a_flush() {
    let mut doc = document(
        r#"<!DOCTYPE html><html><body style="margin:0">
            <div id="box" style="width:100px; height:10px"></div>
        </body></html>"#,
    );
    doc.resolve(5.0);
    let node = doc.query_selector("#box").unwrap().unwrap();
    assert_eq!(doc.get_client_bounding_rect(node).unwrap().width, 100.0);

    doc.set_style_property(node, "width", "250px");
    assert_eq!(doc.get_client_bounding_rect(node).unwrap().width, 100.0);
    doc.flush_layout();
    assert_eq!(doc.get_client_bounding_rect(node).unwrap().width, 250.0);
}

/// An animation that starts during a flush starts at the time of the last
/// frame. Started at time zero it would already be over at the next frame.
#[test]
fn an_animation_started_in_a_flush_starts_at_the_last_frame() {
    let mut doc = document(
        r#"<!DOCTYPE html><html><head><style>
            @keyframes grow { from { width: 0px } to { width: 200px } }
            .on { animation: grow 1s linear both }
        </style></head><body style="margin:0">
            <div id="box" style="width:200px; height:10px"></div>
        </body></html>"#,
    );
    doc.resolve(100.0);
    let node = doc.query_selector("#box").unwrap().unwrap();
    let width = |doc: &HtmlDocument| doc.get_client_bounding_rect(node).unwrap().width;

    doc.mutate()
        .set_attribute(node, blitz_dom::qual_name!("class"), "on");
    doc.flush_layout();
    assert!(
        width(&doc) < 1.0,
        "starts at its first keyframe: {}",
        width(&doc)
    );
    doc.resolve(100.5);
    assert!(
        (width(&doc) - 100.0).abs() < 2.0,
        "half way after half its duration: {}",
        width(&doc)
    );
}
