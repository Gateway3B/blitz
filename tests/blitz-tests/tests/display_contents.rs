//! display:contents — children must lay out as if they were children of the
//! contents element's parent.

use blitz_dom::DocumentConfig;
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::shell::{ColorScheme, Viewport};
use std::sync::Arc;

fn layout_doc(html: &str) -> HtmlDocument {
    let mut doc = HtmlDocument::from_html(
        html,
        DocumentConfig {
            viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    doc
}

#[test]
fn contents_block_children_stack_and_fill_width() {
    let doc = layout_doc(
        r#"<html><body style="margin:0">
            <div style="width:300px;">
                <div style="display:contents;">
                    <div id="a" style="height:50px;"></div>
                    <div id="b" style="height:70px;"></div>
                </div>
            </div>
        </body></html>"#,
    );
    let a = doc.query_selector("#a").unwrap().expect("#a not found");
    let b = doc.query_selector("#b").unwrap().expect("#b not found");
    let la = doc.get_node(a).unwrap().final_layout();
    let lb = doc.get_node(b).unwrap().final_layout();
    assert_eq!(
        (la.size.width, la.size.height),
        (300.0, 50.0),
        "first hoisted block child must fill the grandparent width"
    );
    assert_eq!(
        (lb.size.width, lb.size.height),
        (300.0, 70.0),
        "second hoisted block child must fill the grandparent width"
    );
    assert_eq!(
        lb.location.y - la.location.y,
        50.0,
        "hoisted block children must stack vertically"
    );
}

#[test]
fn scroller_wrapping_contents_gets_full_scroll_size() {
    // The kopuz route-shell shape: a scroll container whose only child is a
    // display:contents wrapper holding tall content.
    let doc = layout_doc(
        r#"<html><body style="margin:0">
            <div id="scroller" style="height:200px; overflow-y:auto;">
                <div style="display:contents;">
                    <div id="tall" style="height:1000px;"></div>
                </div>
            </div>
        </body></html>"#,
    );
    let scroller = doc
        .query_selector("#scroller")
        .unwrap()
        .expect("#scroller not found");
    let tall = doc
        .query_selector("#tall")
        .unwrap()
        .expect("#tall not found");
    let ls = doc.get_node(scroller).unwrap().final_layout();
    let lt = doc.get_node(tall).unwrap().final_layout();
    assert_eq!(
        (lt.size.width, lt.size.height),
        (800.0, 1000.0),
        "content inside the contents wrapper must size normally"
    );
    assert_eq!(
        ls.scrollable_overflow_rect.bottom(),
        1000.0,
        "the scroller's scrollable content size must include the hoisted content"
    );
}

#[test]
fn contents_in_flex_container_hoists_children_as_flex_items() {
    // The kopuz showcase shape: flex rows whose direct children are
    // display:contents wrappers (keyed row wrappers).
    let doc = layout_doc(
        r#"<html><body style="margin:0">
            <div style="display:flex; flex-direction:column; width:300px;">
                <div style="display:contents;">
                    <div id="x" style="height:40px;"></div>
                    <div id="y" style="height:40px;"></div>
                </div>
            </div>
        </body></html>"#,
    );
    let x = doc.query_selector("#x").unwrap().expect("#x not found");
    let y = doc.query_selector("#y").unwrap().expect("#y not found");
    let lx = doc.get_node(x).unwrap().final_layout();
    let ly = doc.get_node(y).unwrap().final_layout();
    assert_eq!(
        (lx.size.width, lx.size.height),
        (300.0, 40.0),
        "hoisted flex item must stretch to the flex container width"
    );
    assert_eq!(
        ly.location.y - lx.location.y,
        40.0,
        "hoisted flex items must stack in the column"
    );
}

#[test]
fn abspos_child_hoisted_through_contents_stretches() {
    // The kopuz route-shell chain: scroll container > display:contents shell
    // > absolute inset:0 page (plus a comment placeholder sibling). The page
    // must stretch to the scroll container's padding box.
    let doc = layout_doc(
        r#"<html><body style="margin:0">
            <div style="position:relative; width:300px; height:200px; overflow-y:auto;">
                <!-- placeholder -->
                <div style="display:contents;">
                    <div id="page" style="position:absolute; inset:0;">
                        <div style="height:5000px;"></div>
                    </div>
                </div>
            </div>
        </body></html>"#,
    );
    let page = doc
        .query_selector("#page")
        .unwrap()
        .expect("#page not found");
    let layout = doc.get_node(page).unwrap().final_layout();
    assert_eq!(
        (layout.size.width, layout.size.height),
        (300.0, 200.0),
        "abspos hoisted through display:contents must stretch to the containing block"
    );
}

#[test]
fn block_inside_contents_inside_inline_fills_width() {
    // The block is hoisted through display:contents into the span, so the span contains a block
    // and the parent must not lay it out in an inline formatting context.
    let doc = layout_doc(
        r#"<html><body style="margin:0">
            <div style="width:300px;">
                <span>
                    <div style="display:contents;">
                        <p id="p" style="margin:0; height:50px;"></p>
                    </div>
                </span>
            </div>
        </body></html>"#,
    );
    let p = doc.query_selector("#p").unwrap().expect("#p not found");
    let lp = doc.get_node(p).unwrap().final_layout();
    assert_eq!(
        (lp.size.width, lp.size.height),
        (300.0, 50.0),
        "block hoisted through display:contents into an inline must fill the container width"
    );
}

/// An element that made a box and then becomes `display: contents` (a style change, or a
/// container query, as g3-ui's header bar at medium widths) gives its children to its
/// parent: none of its old layout children, nor the anonymous blocks it made for mixed
/// content, stay with it. Debug builds check every layout child's `layout_parent` on each
/// resolve, which failed here.
#[test]
fn an_element_turned_to_contents_lets_go_of_its_layout_children() {
    let mut doc = layout_doc(
        r#"<html><body style="margin:0">
            <header id="outer" style="display:flex; width:300px;">
                <div id="bar">
                    text before
                    <div id="row" style="height:40px;"></div>
                </div>
            </header>
        </body></html>"#,
    );
    let bar = doc.query_selector("#bar").unwrap().unwrap();
    let row = doc.query_selector("#row").unwrap().unwrap();
    let outer = doc.query_selector("#outer").unwrap().unwrap();
    assert_eq!(
        doc.get_node(row).unwrap().layout_parent.get(),
        Some(bar),
        "first laid out by the bar"
    );

    doc.set_style_property(bar, "display", "contents");
    doc.resolve(0.0);
    assert_eq!(
        doc.get_node(row).unwrap().layout_parent.get(),
        Some(outer),
        "then by the header, as a flex item"
    );
    assert!(
        doc.get_node(bar)
            .unwrap()
            .layout_children
            .borrow()
            .is_none(),
        "the contents element keeps no layout children"
    );
    assert!(doc.get_node(bar).unwrap().anonymous_blocks.is_empty());

    // And back: the bar makes a box again and lays the row out.
    doc.set_style_property(bar, "display", "block");
    doc.resolve(0.0);
    assert_eq!(doc.get_node(row).unwrap().layout_parent.get(), Some(bar));
    assert_eq!(doc.get_node(row).unwrap().final_layout().size.height, 40.0);
}
