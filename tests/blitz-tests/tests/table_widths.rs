//! A table's used width in the automatic table layout: its specified width,
//! but never less than its columns need (css-tables-3, "the used width of a
//! table": the greater of its resolved width and its minimum width).

use blitz_test_harness::{Harness, HarnessOptions};

fn table_width(body: &str) -> f32 {
    let harness = Harness::from_html_with(
        &format!(
            "<html><head><style>body {{ margin: 0 }} table {{ border-spacing: 0 }} \
             td {{ padding: 0 }}</style></head><body>{body}</body></html>"
        ),
        HarnessOptions::default(),
    );
    harness.layout_rect("table").width
}

#[test]
fn a_percentage_width_table_is_its_containers_width_when_its_columns_fit() {
    let width = table_width(
        r#"<div style="width: 200px"><table style="width: 100%"><tr><td>a</td><td>b</td></tr></table></div>"#,
    );
    assert_eq!(width, 200.0);
}

#[test]
fn a_percentage_width_table_grows_to_what_its_columns_need() {
    let width = table_width(
        r#"<div style="width: 200px"><table style="width: 100%"><tr><td><div style="width: 300px; height: 10px"></div></td></tr></table></div>"#,
    );
    assert_eq!(width, 300.0);
}

#[test]
fn a_fixed_width_table_grows_to_what_its_columns_need() {
    let width = table_width(
        r#"<table style="width: 150px"><tr><td><div style="width: 120px"></div></td><td><div style="width: 80px"></div></td></tr></table>"#,
    );
    assert_eq!(width, 200.0);
}

fn cell_widths(body: &str) -> Vec<f32> {
    let harness = Harness::from_html_with(
        &format!(
            "<html><head><style>body {{ margin: 0 }} table {{ border-spacing: 0 }} \
             td {{ padding: 0 }}</style></head><body>{body}</body></html>"
        ),
        HarnessOptions::default(),
    );
    harness
        .query_all("td")
        .into_iter()
        .map(|cell| harness.layout_rect_of(cell).width)
        .collect()
}

#[test]
fn cell_widths_shrink_to_fit_a_narrower_table() {
    let widths = cell_widths(
        r#"<table style="width: 100px"><tr><td style="width: 80px">a</td><td style="width: 80px">b</td></tr></table>"#,
    );
    assert_eq!(widths, vec![50.0, 50.0]);
}

#[test]
fn cell_widths_size_an_auto_width_table() {
    let width = table_width(
        r#"<table><tr><td style="width: 80px">a</td><td style="width: 60px">b</td></tr></table>"#,
    );
    assert_eq!(width, 140.0);
}

#[test]
fn a_cell_keeps_room_for_content_wider_than_its_width() {
    let widths = cell_widths(
        r#"<table style="width: 100px"><tr><td style="width: 20px"><div style="width: 70px"></div></td><td style="width: 80px">b</td></tr></table>"#,
    );
    assert!(widths[0] >= 70.0, "{widths:?}");
}
