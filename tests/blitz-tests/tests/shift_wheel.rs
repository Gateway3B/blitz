//! Shift turns a mouse wheel's vertical scroll horizontal, as in browsers; a trackpad's
//! scroll is left as it comes.

use blitz_dom::{Document, DocumentConfig, FontContext};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::{
    events::{
        BlitzPointerEvent, BlitzPointerId, BlitzWheelDelta, BlitzWheelEvent, BlitzWheelSource,
        MouseEventButton, MouseEventButtons, Point, PointerCoords, PointerDetails, UiEvent,
    },
    shell::{ColorScheme, Viewport},
};
use keyboard_types::Modifiers;
use std::sync::Arc;

const HTML: &str = r#"<html><body style="margin:0">
    <div id="scroller" style="width:200px; height:100px; overflow:auto">
        <div style="width:1000px; height:1000px"></div>
    </div>
</body></html>"#;

fn doc() -> HtmlDocument {
    let mut doc = HtmlDocument::from_html(
        HTML,
        DocumentConfig {
            viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            font_ctx: Some(FontContext::new()),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    doc
}

fn wheel(doc: &mut HtmlDocument, delta_y: f64, mods: Modifiers, source: BlitzWheelSource) {
    let coords = PointerCoords {
        page_x: 50.0,
        page_y: 50.0,
        screen_x: 50.0,
        screen_y: 50.0,
        client_x: 50.0,
        client_y: 50.0,
    };
    doc.handle_ui_event(UiEvent::PointerMove(BlitzPointerEvent {
        id: BlitzPointerId::MOUSE,
        is_primary: true,
        coords,
        button: MouseEventButton::Main,
        buttons: MouseEventButtons::empty(),
        mods: Default::default(),
        details: PointerDetails::default(),
        element: Point::default(),
        active_pointers: Default::default(),
    }));
    doc.handle_ui_event(UiEvent::Wheel(BlitzWheelEvent {
        delta: BlitzWheelDelta::Pixels(0.0, delta_y),
        phase: Default::default(),
        source,
        coords,
        buttons: MouseEventButtons::empty(),
        mods,
        element: Point::default(),
    }));
}

fn offset(doc: &HtmlDocument) -> (f64, f64) {
    let id = doc.query_selector("#scroller").unwrap().unwrap();
    let offset = doc.get_node(id).unwrap().scroll_offset();
    (offset.x, offset.y)
}

#[test]
fn shift_scrolls_a_mouse_wheel_sideways() {
    let mut doc = doc();
    wheel(&mut doc, -30.0, Modifiers::SHIFT, BlitzWheelSource::Wheel);
    assert_eq!(offset(&doc), (30.0, 0.0));
    wheel(&mut doc, -30.0, Modifiers::empty(), BlitzWheelSource::Wheel);
    assert_eq!(offset(&doc), (30.0, 30.0));
}

#[test]
fn shift_leaves_a_trackpad_alone() {
    let mut doc = doc();
    wheel(&mut doc, -30.0, Modifiers::SHIFT, BlitzWheelSource::Finger);
    assert_eq!(offset(&doc), (0.0, 30.0));
}
