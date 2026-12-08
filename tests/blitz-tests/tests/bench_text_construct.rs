//! How long a style pass takes when 300 rows of text change, as in the latency probe
//! (g3/latency-probe), and when something around them changes but not their text. Ignored:
//! run them with `--ignored --nocapture bench_text` and compare builds (for one,
//! `--features blitz-dom/parallel-construct`).
//!
//! `BENCH_PASSES` sets how many passes (30), more to profile the loop rather than the setup.
//! `BENCH_IDLE_MS` rests this long before each pass, as an app rests between taps (a CPU left
//! idle slows its clock). `BENCH_ROW_WORDS` adds that many words to each row's text, to tell
//! the cost per row from the cost per character.

use blitz_dom::{BaseDocument, DocumentMutator, qual_name};
use blitz_test_harness::{Harness, HarnessOptions};
use blitz_traits::node_id::NodeId;
use std::time::Instant;

struct Rows {
    harness: Harness,
    /// The rows' text nodes, whose text Dioxus sets in place when a row changes.
    texts: Vec<NodeId>,
    body: NodeId,
}

/// The words `BENCH_ROW_WORDS` adds to each row.
fn padding() -> String {
    " and more".repeat(env("BENCH_ROW_WORDS").unwrap_or(0) / 2)
}

fn rows() -> Rows {
    let padding = padding();
    let rows: String = (0..300)
        .map(|i| format!("<div class=row id=r{i}>Row {i}, version 0{padding}</div>"))
        .collect();
    let mut harness = Harness::from_html_with(
        &format!(
            "<html><body style='margin:0; font: 16px sans-serif'><style>.row {{ height: 22px }} \
             .red .row {{ color: red }} .padded {{ padding-left: 8px }}</style>{rows}</body></html>"
        ),
        HarnessOptions {
            width: 800,
            height: 1280,
            scale: 1.5,
            ..Default::default()
        },
    );
    harness.pump();
    let texts = (0..300)
        .map(|i| {
            let row = harness.node(&format!("#r{i}"));
            harness.base().get_node(row).unwrap().children[0]
        })
        .collect();
    let body = harness.node("body");
    Rows {
        harness,
        texts,
        body,
    }
}

/// What a pass changes.
struct Ids {
    texts: Vec<NodeId>,
    body: NodeId,
}

fn env<T: std::str::FromStr>(name: &str) -> Option<T> {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
}

/// Times the style pass after each of `passes` calls of `change` (given the pass number).
fn bench(what: &str, mut change: impl FnMut(&Ids, &mut DocumentMutator<'_>, usize)) {
    let Rows {
        mut harness,
        texts,
        body,
    } = rows();
    let ids = Ids { texts, body };
    let idle = env("BENCH_IDLE_MS").map(std::time::Duration::from_millis);
    let passes = env("BENCH_PASSES").unwrap_or(30);
    let mut times = Vec::new();
    for pass in 1..=passes {
        if let Some(idle) = idle {
            std::thread::sleep(idle);
        }
        {
            let mut doc = harness.base_mut();
            let doc: &mut BaseDocument = &mut doc;
            change(&ids, &mut doc.mutate(), pass);
        }
        let start = Instant::now();
        harness.pump();
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "style pass with {what}: median {:.2} ms, min {:.2} ms",
        times[times.len() / 2],
        times[0]
    );
}

#[test]
#[ignore]
fn bench_text_three_hundred_rows_of_new_text() {
    let padding = padding();
    bench("300 rows of new text", |rows, mutator, pass| {
        for (i, &id) in rows.texts.iter().enumerate() {
            mutator.set_node_text(id, &format!("Row {i}, version {pass}{padding}"));
        }
    });
}

#[test]
#[ignore]
fn bench_text_one_row_of_new_text() {
    bench("1 of 300 rows of new text", |rows, mutator, pass| {
        mutator.set_node_text(rows.texts[150], &format!("Row 150, version {pass}"));
    });
}

#[test]
#[ignore]
fn bench_text_new_colour_for_every_row() {
    bench("a new colour for 300 rows", |rows, mutator, pass| {
        let class = if pass % 2 == 1 { "red" } else { "" };
        mutator.set_attribute(rows.body, qual_name!("class"), class);
    });
}

#[test]
#[ignore]
fn bench_text_new_padding_around_every_row() {
    bench("new padding around 300 rows", |rows, mutator, pass| {
        let class = if pass % 2 == 1 { "padded" } else { "" };
        mutator.set_attribute(rows.body, qual_name!("class"), class);
    });
}

#[test]
#[ignore]
fn bench_text_row_added_above_the_rest() {
    let mut added = None;
    bench("a row added above 300 rows", |ids, mutator, pass| {
        if let Some(row) = added.take() {
            mutator.remove_and_drop_node(row);
            return;
        }
        let first_row = mutator.parent_id(ids.texts[0]).unwrap();
        let row = mutator.create_element(qual_name!("div"), Vec::new());
        mutator.set_attribute(row, qual_name!("class"), "row");
        let text = mutator.create_text_node(&format!("A new row, pass {pass}"));
        mutator.append_children(row, &[text]);
        mutator.insert_nodes_before(first_row, &[row]);
        added = Some(row);
    });
}

#[test]
#[ignore]
fn bench_text_last_row_moved_to_the_top() {
    bench(
        "the last of 300 rows moved to the top",
        |ids, mutator, _| {
            let first = mutator.child_ids(ids.body)[1];
            let last = *mutator.child_ids(ids.body).last().unwrap();
            mutator.insert_nodes_before(first, &[last]);
        },
    );
}

/// How long hit testing takes for a point above 300 rows, as for a tap on the latency
/// probe's counter: children are tested in reverse paint order, so all the rows come first.
#[test]
#[ignore]
fn bench_text_hit_above_three_hundred_rows() {
    let Rows { harness, texts, .. } = rows();
    let first_row = harness.base().get_node(texts[0]).unwrap().parent.unwrap();
    let passes = env("BENCH_PASSES").unwrap_or(30) * 100;
    let doc = harness.base();
    let mut times = Vec::new();
    for _ in 0..passes {
        let start = Instant::now();
        let hit = doc.hit(10.0, 5.0);
        times.push(start.elapsed().as_secs_f64() * 1e6);
        assert_eq!(
            hit.map(|hit| hit.node_id),
            Some(first_row),
            "the point is on the first row"
        );
    }
    times.sort_by(f64::total_cmp);
    println!(
        "hit test above 300 rows: median {:.1} us, min {:.1} us",
        times[times.len() / 2],
        times[0]
    );
}
