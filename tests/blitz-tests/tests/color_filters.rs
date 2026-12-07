//! `filter: brightness()`, `invert()`, `grayscale()` and the other color filters change the
//! colors an element paints (Vello draws no color filter layers); `opacity()` fades it.

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::DocumentConfig;
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_paint::paint_scene;
use blitz_traits::shell::{ColorScheme, Viewport};
use std::sync::Arc;

/// The pixel at (25, 25) of a 50px box styled `style`, inside a white page.
fn pixel(style: &str) -> [u8; 3] {
    let html = format!(
        r#"<html><body style="margin:0; background:#fff">
            <div style="width:50px; height:50px; {style}"><div style="width:50px; height:50px"></div></div>
        </body></html>"#
    );
    let mut doc = HtmlDocument::from_html(
        &html,
        DocumentConfig {
            viewport: Some(Viewport::new(60, 60, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    let buffer = render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| paint_scene(scene, doc.as_mut(), 1.0, 60, 60, 0, 0),
        60,
        60,
    );
    let idx = (25 * 60 + 25) * 4;
    [buffer[idx], buffer[idx + 1], buffer[idx + 2]]
}

fn near(actual: [u8; 3], expected: [u8; 3]) -> bool {
    actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 2)
}

#[test]
fn brightness_darkens() {
    let p = pixel("background: #ff0000; filter: brightness(0.5)");
    assert!(near(p, [128, 0, 0]), "{p:?}");
}

#[test]
fn invert_and_grayscale() {
    let p = pixel("background: #ffff00; filter: invert(1)");
    assert!(near(p, [0, 0, 255]), "{p:?}");
    let p = pixel("background: #ff0000; filter: grayscale(1)");
    assert!(near(p, [54, 54, 54]), "{p:?}");
}

#[test]
fn filters_reach_descendants_and_compose() {
    // The color is on the child; the parent's filters apply to it, in order.
    let p = pixel("filter: brightness(0.5) invert(1); --x: 0");
    assert!(
        near(p, [255, 255, 255]),
        "white page under a transparent box: {p:?}"
    );
    let html_child = "filter: brightness(0.5) invert(1)";
    let p = pixel(&format!("{html_child}; background: #ff0000"));
    assert!(near(p, [127, 255, 255]), "{p:?}");
}

#[test]
fn opacity_filter_fades() {
    let p = pixel("background: #000; filter: opacity(0.5)");
    assert!(near(p, [128, 128, 128]), "{p:?}");
}

#[test]
fn images_are_filtered_too() {
    use blitz_dom::node::{ImageData, RasterImageData, Status};
    let html = r#"<html><body style="margin:0; background:#fff">
        <div id="box" style="width:50px; height:50px; background: url('https://example.com/red.png'); filter: invert(1)"></div>
    </body></html>"#;
    let mut doc = HtmlDocument::from_html(
        html,
        DocumentConfig {
            viewport: Some(Viewport::new(60, 60, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    let id = doc.query_selector("#box").unwrap().unwrap();
    {
        let red: Vec<u8> = std::iter::repeat_n([255u8, 0, 0, 255], 50 * 50)
            .flatten()
            .collect();
        let element = doc.get_node_mut(id).unwrap().element_data_mut().unwrap();
        for layer in element.background_images.iter_mut().flatten() {
            layer.status = Status::Ok;
            layer.image = ImageData::Raster(RasterImageData::new(50, 50, Arc::new(red.clone())));
        }
    }
    doc.resolve(0.0);
    let buffer = render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| paint_scene(scene, doc.as_mut(), 1.0, 60, 60, 0, 0),
        60,
        60,
    );
    let idx = (25 * 60 + 25) * 4;
    let p = [buffer[idx], buffer[idx + 1], buffer[idx + 2]];
    assert!(near(p, [0, 255, 255]), "inverted red is cyan: {p:?}");
}
