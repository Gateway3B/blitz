//! A scroll container's own client rect does not move when its content
//! scrolls; its children's rects do.

use blitz_dom::DocumentConfig;
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::shell::{ColorScheme, Viewport};
use std::sync::Arc;

#[test]
fn scrolling_moves_the_content_and_not_the_box() {
    let mut doc = HtmlDocument::from_html(
        r#"<!DOCTYPE html><html><body style="margin:0">
            <div id="scroller" style="margin:20px; width:100px; height:50px; overflow:auto">
                <div id="child" style="height:400px"></div>
            </div>
        </body></html>"#,
        DocumentConfig {
            viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    let scroller = doc.query_selector("#scroller").unwrap().unwrap();
    let child = doc.query_selector("#child").unwrap().unwrap();
    let top = |doc: &HtmlDocument, id| doc.get_client_bounding_rect(id).unwrap().y;
    assert_eq!((top(&doc, scroller), top(&doc, child)), (20.0, 20.0));

    doc.get_node_mut(scroller).unwrap().scroll_offset_mut().y = 30.0;
    assert_eq!(top(&doc, scroller), 20.0);
    assert_eq!(top(&doc, child), -10.0);
}
