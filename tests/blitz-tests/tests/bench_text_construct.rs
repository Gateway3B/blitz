//! How long a style pass takes when 300 rows of text all change, as in the latency
//! probe (g3/latency-probe). Ignored: run it with `--ignored --nocapture` and compare
//! builds (for one, `--features blitz-dom/parallel-construct`).

use blitz_test_harness::{Harness, HarnessOptions};
use std::time::Instant;

#[test]
#[ignore]
fn three_hundred_rows_of_new_text() {
    let rows: String = (0..300)
        .map(|i| format!("<div class=row id=r{i}>Row {i}, version 0</div>"))
        .collect();
    let mut harness = Harness::from_html_with(
        &format!(
            "<html><body style='margin:0; font: 16px sans-serif'><style>.row {{ height: 22px }}</style>{rows}</body></html>"
        ),
        HarnessOptions {
            width: 800,
            height: 1280,
            scale: 1.5,
            ..Default::default()
        },
    );
    harness.pump();
    // The text nodes, whose text Dioxus sets in place when a row changes.
    let ids: Vec<_> = (0..300)
        .map(|i| {
            let row = harness.node(&format!("#r{i}"));
            harness.base().get_node(row).unwrap().children[0]
        })
        .collect();
    let mut times = Vec::new();
    for version in 1..=30 {
        {
            let mut doc = harness.base_mut();
            let mut mutator = doc.mutate();
            for (i, &id) in ids.iter().enumerate() {
                mutator.set_node_text(id, &format!("Row {i}, version {version}"));
            }
        }
        let start = Instant::now();
        harness.pump();
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "style pass with 300 rows of new text: median {:.2} ms, min {:.2} ms",
        times[times.len() / 2],
        times[0]
    );
}
