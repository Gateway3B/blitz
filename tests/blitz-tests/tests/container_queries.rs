//! Container size queries are evaluated against the container's laid-out
//! content box, so a resolve restyles a container's descendants (and lays out
//! again) whenever layout changed that box.

use blitz_dom::DocumentConfig;
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::shell::{ColorScheme, Viewport};
use std::sync::Arc;

const HTML: &str = r#"<!DOCTYPE html>
<html><head><style>
    body { margin: 0; }
    #shell { container-type: inline-size; width: 50%; padding: 0 10px; box-sizing: border-box; }
    #item { width: 10px; height: 10px; transition: width 1s; }
    @container (min-width: 400px) { #item { width: 30px; } }
    #unit { width: 10cqw; height: 10px; }

    #outer { container-type: inline-size; width: 300px; }
    #outer.narrow { width: 150px; }
    #inner { container-type: inline-size; width: 50px; }
    @container (min-width: 250px) { #inner { width: 220px; } }
    #leaf { width: 1px; height: 1px; }
    @container (min-width: 200px) { #leaf { width: 2px; } }
</style></head>
<body>
    <div id="shell"><div id="item"></div><div id="unit"></div></div>
    <div id="outer"><div id="inner"><div id="leaf"></div></div></div>
</body></html>
"#;

fn make_doc(width: u32) -> HtmlDocument {
    HtmlDocument::from_html(
        HTML,
        DocumentConfig {
            viewport: Some(Viewport::new(width, 600, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            ..Default::default()
        },
    )
}

fn used_width(doc: &HtmlDocument, selector: &str) -> f32 {
    let id = doc.query_selector(selector).unwrap().unwrap();
    doc.get_node(id).unwrap().final_layout().size.width
}

#[test]
fn query_matches_on_first_resolve_without_transitioning() {
    // 1000px viewport: #shell is 500px wide with a 480px content box.
    let mut doc = make_doc(1000);
    doc.resolve(0.0);

    // The query matches from the start. The unmatched style was never painted,
    // so `transition: width` must not animate from it.
    assert_eq!(used_width(&doc, "#item"), 30.0);
    assert!(!doc.is_animating());
    // Container units resolve against the content box (480px), not the border box.
    assert_eq!(used_width(&doc, "#unit"), 48.0);
}

#[test]
fn query_does_not_match_a_narrow_container() {
    // 600px viewport: content box is 280px.
    let mut doc = make_doc(600);
    doc.resolve(0.0);

    assert_eq!(used_width(&doc, "#item"), 10.0);
    assert_eq!(used_width(&doc, "#unit"), 28.0);
}

#[test]
fn resize_across_the_breakpoint_restyles_descendants() {
    let mut doc = make_doc(600);
    doc.resolve(0.0);
    assert_eq!(used_width(&doc, "#item"), 10.0);

    doc.viewport_mut().window_size = (1000, 600);
    doc.resolve(0.0);
    // The query flips in the same resolve that resized the container. This is
    // a real style change, so the width transition starts from the old value.
    assert!(doc.is_animating());
    assert_eq!(used_width(&doc, "#unit"), 48.0);
    doc.resolve(2.0);
    assert_eq!(used_width(&doc, "#item"), 30.0);

    doc.viewport_mut().window_size = (600, 600);
    doc.resolve(3.0);
    doc.resolve(5.0);
    assert_eq!(used_width(&doc, "#item"), 10.0);
    assert_eq!(used_width(&doc, "#unit"), 28.0);
}

#[test]
fn nested_containers_settle_in_one_resolve() {
    let mut doc = make_doc(1000);
    doc.resolve(0.0);

    // #outer is 300px, so #inner becomes 220px, so #leaf's query matches.
    assert_eq!(used_width(&doc, "#inner"), 220.0);
    assert_eq!(used_width(&doc, "#leaf"), 2.0);
}

#[test]
fn class_change_that_resizes_a_container_updates_its_queries() {
    let mut doc = make_doc(1000);
    doc.resolve(0.0);
    assert_eq!(used_width(&doc, "#leaf"), 2.0);

    let outer = doc.query_selector("#outer").unwrap().unwrap();
    doc.mutate().set_attribute(
        outer,
        blitz_dom::qual_name!("class"),
        "narrow",
    );
    doc.resolve(0.0);

    // #outer is 150px: #inner falls back to 50px and #leaf's query stops matching.
    assert_eq!(used_width(&doc, "#inner"), 50.0);
    assert_eq!(used_width(&doc, "#leaf"), 1.0);
}
