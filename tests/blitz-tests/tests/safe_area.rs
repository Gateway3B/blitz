//! `env(safe-area-inset-*)` reports the insets the shell gives the viewport, and
//! a page asks to be laid out under the system's bars as it does in a browser,
//! with `viewport-fit=cover` in its viewport `<meta>`.

use blitz_test_harness::{Harness, HarnessOptions};
use blitz_traits::shell::{Insets, ViewportFit};

fn page(meta: &str) -> String {
    format!(
        "<html><head>{meta}<style>body {{ margin: 0 }} \
         #t {{ padding: env(safe-area-inset-top) env(safe-area-inset-right) \
         env(safe-area-inset-bottom) env(safe-area-inset-left) }}</style></head>\
         <body><div id=t></div></body></html>"
    )
}

fn harness(meta: &str) -> Harness {
    Harness::from_html_with(
        &page(meta),
        HarnessOptions {
            width: 600,
            height: 900,
            scale: 1.5,
            ..Default::default()
        },
    )
}

/// The padding of `#t`, top, right, bottom and left, in CSS pixels.
fn padding(harness: &mut Harness) -> [f32; 4] {
    harness.pump();
    let node = harness.node("#t");
    let doc = harness.base();
    let padding = doc.get_node(node).unwrap().final_layout().padding;
    [padding.top, padding.right, padding.bottom, padding.left]
}

#[test]
fn env_reports_the_viewport_insets_in_css_pixels() {
    let mut harness = harness("");
    assert_eq!(padding(&mut harness), [0.0; 4]);

    harness.base_mut().viewport_mut().safe_area_insets = Insets::new(36, 0, 72, 15);
    assert_eq!(padding(&mut harness), [24.0, 0.0, 48.0, 10.0]);

    harness.base_mut().viewport_mut().safe_area_insets = Insets::ZERO;
    assert_eq!(padding(&mut harness), [0.0; 4]);
}

#[test]
fn a_page_covers_the_screen_when_its_viewport_meta_asks() {
    let fit = |meta: &str| {
        let mut harness = harness(meta);
        harness.pump();
        harness.base().viewport_fit()
    };
    assert_eq!(fit(""), ViewportFit::Auto);
    assert_eq!(
        fit(r#"<meta name="viewport" content="width=device-width, initial-scale=1">"#),
        ViewportFit::Auto
    );
    assert_eq!(
        fit(r#"<meta name="viewport" content="width=device-width, viewport-fit=cover">"#),
        ViewportFit::Cover
    );
    // The last viewport tag wins, as Dioxus adds its own before an app's.
    assert_eq!(
        fit(concat!(
            r#"<meta name="viewport" content="width=device-width">"#,
            r#"<meta name="Viewport" content="initial-scale=1.0; viewport-fit = Cover">"#
        )),
        ViewportFit::Cover
    );
}
