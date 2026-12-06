//! A sticky element is clipped by the scroll container it sticks in, as every
//! other descendant is: the sticky first column of a table in a scroll box
//! does not hang out below it.

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_paint::paint_scene;

use crate::counting_scene::{HEIGHT, SCALE, WIDTH, document};

const STYLE: &str = "
    body { background: white }
    .scroller { height: 60px; width: 150px; overflow: auto }
    table { border-collapse: collapse }
    th { position: sticky; left: 0; z-index: 1; background: rgb(255, 0, 0); width: 40px; height: 20px; padding: 0 }
    td { width: 300px; height: 20px; padding: 0; background: rgb(0, 0, 255) }";

/// The color of the device pixel at CSS pixel (`x`, `y`).
fn pixel(body: &str, x: f32, y: f32) -> [u8; 4] {
    let mut doc = document(STYLE, body);
    let buffer = render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| paint_scene(scene, &mut doc, SCALE as f64, WIDTH, HEIGHT, 0, 0),
        WIDTH,
        HEIGHT,
    );
    let (px, py) = ((x * SCALE) as usize, (y * SCALE) as usize);
    let at = (py * WIDTH as usize + px) * 4;
    buffer[at..at + 4].try_into().unwrap()
}

fn rows(count: usize) -> String {
    let row = "<tr><th></th><td></td></tr>";
    format!(
        r#"<div class="scroller"><table>{}</table></div>"#,
        row.repeat(count)
    )
}

#[test]
fn sticky_cells_are_clipped_by_their_scroll_container() {
    // Inside the scroller: the sticky cell and the cell beside it.
    assert_eq!(pixel(&rows(10), 10.0, 10.0), [255, 0, 0, 255]);
    assert_eq!(pixel(&rows(10), 100.0, 10.0), [0, 0, 255, 255]);
    // Below it, where the rows it hides would be: nothing of either.
    assert_eq!(pixel(&rows(10), 100.0, 100.0), [255, 255, 255, 255]);
    assert_eq!(pixel(&rows(10), 10.0, 100.0), [255, 255, 255, 255]);
}

#[test]
fn sticky_cells_are_not_hit_outside_their_scroll_container() {
    let doc = document(STYLE, &rows(10));
    let hit = |x: f32, y: f32| {
        let hit = doc.hit(x, y)?;
        let node = doc.get_node(hit.node_id)?;
        Some(node.element_data()?.name.local.to_string())
    };
    assert_eq!(hit(10.0, 10.0).as_deref(), Some("th"));
    assert_ne!(hit(10.0, 100.0).as_deref(), Some("th"));
}
