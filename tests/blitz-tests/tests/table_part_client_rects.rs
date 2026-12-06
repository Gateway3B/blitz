//! Table rows and row groups have no layout box of their own (cells are placed
//! in the table's grid), but `getBoundingClientRect()` on them still answers:
//! they span their cells.

use blitz_dom::DocumentConfig;
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::shell::{ColorScheme, Viewport};
use std::sync::Arc;

const HTML: &str = r#"<!DOCTYPE html>
<html><head><style>
    body { margin: 10px; }
    table { border-collapse: separate; border-spacing: 0; }
    td, th { padding: 0; width: 50px; height: 20px; }
    .gone { display: none; }
</style></head>
<body>
    <table>
        <thead><tr id="head-row"><th>a</th><th>b</th><th>c</th></tr></thead>
        <tbody id="body">
            <tr id="row-1"><td>1</td><td>2</td><td>3</td></tr>
            <tr id="row-2"><td>4</td><td class="gone">5</td><td>6</td></tr>
        </tbody>
    </table>
</body></html>
"#;

fn rect(doc: &HtmlDocument, selector: &str) -> (f64, f64, f64, f64) {
    let id = doc.query_selector(selector).unwrap().unwrap();
    let rect = doc.get_client_bounding_rect(id).unwrap();
    (rect.x, rect.y, rect.width, rect.height)
}

fn make_doc() -> HtmlDocument {
    let mut doc = HtmlDocument::from_html(
        HTML,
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
fn a_row_spans_its_cells() {
    let doc = make_doc();
    assert_eq!(rect(&doc, "#head-row"), (10.0, 10.0, 150.0, 20.0));
    assert_eq!(rect(&doc, "#row-1"), (10.0, 30.0, 150.0, 20.0));
}

#[test]
fn a_row_group_spans_its_rows() {
    let doc = make_doc();
    assert_eq!(rect(&doc, "thead"), (10.0, 10.0, 150.0, 20.0));
    assert_eq!(rect(&doc, "#body"), (10.0, 30.0, 150.0, 40.0));
}

#[test]
fn a_hidden_cell_does_not_stretch_its_row_to_the_origin() {
    let doc = make_doc();
    let (x, y, _, height) = rect(&doc, "#row-2");
    assert_eq!((x, y, height), (10.0, 50.0, 20.0));
}
