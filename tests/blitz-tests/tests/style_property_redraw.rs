//! Setting or removing an inline style property from Rust changes what is
//! painted, but goes through no mutator, so unless it asks for a frame itself
//! nothing does. A swipe row dragged by setting `--offset` on each pointer move
//! followed the finger for one move (which also changed an attribute, through
//! the mutator) and then stopped on screen while its style kept changing.

use blitz_dom::{DocumentConfig, NodeId};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::shell::{ColorScheme, ShellProvider, Viewport};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Default)]
struct RecordingShell {
    redraws: AtomicUsize,
}
impl ShellProvider for RecordingShell {
    fn request_redraw(&self) {
        self.redraws.fetch_add(1, Ordering::Relaxed);
    }
}
impl RecordingShell {
    fn take_redraws(&self) -> usize {
        self.redraws.swap(0, Ordering::Relaxed)
    }
}

fn make_doc() -> (HtmlDocument, Arc<RecordingShell>, NodeId) {
    let shell = Arc::new(RecordingShell::default());
    let mut doc = HtmlDocument::from_html(
        r#"<html><body><div id="row" style="--offset: 0px"></div></body></html>"#,
        DocumentConfig {
            viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            shell_provider: Some(shell.clone() as _),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    let row = doc.query_selector("#row").unwrap().unwrap();
    shell.take_redraws();
    (doc, shell, row)
}

#[test]
fn setting_a_style_property_requests_a_redraw() {
    let (mut doc, shell, row) = make_doc();
    for offset in 1..=3 {
        doc.set_style_property(row, "--offset", &format!("{offset}px"));
        assert_eq!(shell.take_redraws(), 1, "move {offset}");
    }
}

#[test]
fn setting_a_style_property_to_its_value_requests_nothing() {
    let (mut doc, shell, row) = make_doc();
    doc.set_style_property(row, "--offset", "0px");
    assert_eq!(shell.take_redraws(), 0);
}

#[test]
fn removing_a_style_property_requests_a_redraw() {
    let (mut doc, shell, row) = make_doc();
    doc.remove_style_property(row, "--offset");
    assert_eq!(shell.take_redraws(), 1);
    // It is gone, so nothing changes.
    doc.remove_style_property(row, "--offset");
    assert_eq!(shell.take_redraws(), 0);
}
