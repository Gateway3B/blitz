//! `position: sticky`: a box that scrolls with its content until an inset edge of the
//! nearest scrollport is reached, then stays there for as long as its containing block
//! allows. Layout is unaffected; painting, hit testing and client rects follow the box.

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::NodeId;
use blitz_paint::paint_scene;
use blitz_test_harness::{Harness, HarnessOptions};

const W: u32 = 300;
const H: u32 = 400;

fn harness(body: &str) -> Harness {
    let html = format!(
        "<html><head><style>\
         body {{ margin: 0; background: #fff }}\
         #scroller {{ width: 200px; height: 200px; overflow: auto }}\
         #head {{ position: sticky; top: 0; height: 30px; background: rgb(0, 128, 0) }}\
         </style></head><body>{body}</body></html>"
    );
    Harness::from_html_with(
        &html,
        HarnessOptions {
            width: W,
            height: H,
            ..Default::default()
        },
    )
}

/// A scroller whose content is a 100px spacer, a 600px section that starts with the sticky
/// header, and a 1000px spacer. The header's in-flow position is 100px down the content.
fn section_in_scroller(head_style: &str) -> Harness {
    harness(&format!(
        "<div id=scroller>\
         <div style='height: 100px'></div>\
         <section style='height: 600px'>\
         <div id=head style='{head_style}'><button id=action style='display: block; \
         width: 40px; height: 20px; margin: 0; padding: 0; border: 0'></button></div>\
         </section>\
         <div style='height: 1000px'></div>\
         </div>"
    ))
}

/// A page that scrolls in the viewport: a 100px spacer, the header, then 3000px.
fn header_in_page() -> Harness {
    harness(
        "<div style='height: 100px'></div>\
         <div id=head style='top: 10px'></div>\
         <div style='height: 3000px'></div>",
    )
}

fn scroll(harness: &mut Harness, selector: &str, y: f64) {
    let node = harness.node(selector);
    harness.base_mut().scroll_node_by(node, 0.0, -y);
    harness.pump();
}

fn scroll_page(harness: &mut Harness, y: f64) {
    harness.base_mut().scroll_viewport_by(0.0, -y);
    harness.pump();
}

/// The client (viewport-relative) position of a box.
fn client_xy(harness: &Harness, selector: &str) -> (f64, f64) {
    let node = harness.node(selector);
    let rect = harness.base().get_client_bounding_rect(node).unwrap();
    (rect.x, rect.y)
}

fn client_y(harness: &Harness, selector: &str) -> f64 {
    client_xy(harness, selector).1
}

fn hit(harness: &Harness, x: f32, y: f32) -> Option<NodeId> {
    harness.hit(x, y).map(|hit| hit.node_id)
}

fn render(harness: &mut Harness) -> Vec<u8> {
    let mut doc = harness.base_mut();
    render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| paint_scene(scene, &mut doc, 1.0, W, H, 0, 0),
        W,
        H,
    )
}

fn is_green(buffer: &[u8], x: u32, y: u32) -> bool {
    let i = ((y * W + x) * 4) as usize;
    buffer[i] < 60 && buffer[i + 1] > 90 && buffer[i + 2] < 60
}

#[test]
fn scrolls_with_its_content_until_the_inset_edge_is_reached() {
    let mut harness = section_in_scroller("");
    assert_eq!(client_y(&harness, "#head"), 100.0);

    scroll(&mut harness, "#scroller", 60.0);
    assert_eq!(client_y(&harness, "#head"), 40.0);

    // Layout does not change: only where the box is drawn.
    let head = harness.node("#head");
    let in_flow = harness
        .base()
        .get_node(head)
        .unwrap()
        .final_layout()
        .location;
    assert_eq!(in_flow.y, 0.0, "relative to the section");
}

#[test]
fn sticks_to_the_top_of_a_scrolling_ancestor() {
    let mut harness = section_in_scroller("");
    scroll(&mut harness, "#scroller", 150.0);
    assert_eq!(client_y(&harness, "#head"), 0.0);

    scroll(&mut harness, "#scroller", 300.0);
    assert_eq!(client_y(&harness, "#head"), 0.0);

    // And goes back to its place when scrolled back.
    scroll(&mut harness, "#scroller", -400.0);
    assert_eq!(client_y(&harness, "#head"), 50.0);
}

#[test]
fn the_inset_is_measured_from_the_padding_edge_of_the_scroller() {
    let mut harness = harness(
        "<div id=scroller style='border: 10px solid; padding: 20px; margin-top: 50px'>\
         <div style='height: 100px'></div>\
         <div id=head style='top: 5px'></div>\
         <div style='height: 1000px'></div>\
         </div>",
    );
    scroll(&mut harness, "#scroller", 400.0);
    // margin 50 + border 10 + top 5
    assert_eq!(client_y(&harness, "#head"), 65.0);
}

#[test]
fn is_released_when_its_containing_block_scrolls_out() {
    let mut harness = section_in_scroller("");

    // The section ends 700px down the content. With 10px of it left in view the 30px
    // header no longer fits under the top edge and is pushed out by the section's end.
    scroll(&mut harness, "#scroller", 690.0);
    assert_eq!(client_y(&harness, "#head"), -20.0);

    scroll(&mut harness, "#scroller", 110.0);
    assert_eq!(client_y(&harness, "#head"), -130.0);
}

#[test]
fn bottom_sticks_to_the_bottom_of_the_scrollport() {
    let mut harness = harness(
        "<div id=scroller>\
         <div style='height: 500px'></div>\
         <div id=head style='top: auto; bottom: 0'></div>\
         <div style='height: 500px'></div>\
         </div>",
    );
    // In flow the footer is below the 200px scrollport: it is pulled up to its bottom.
    assert_eq!(client_y(&harness, "#head"), 170.0);

    scroll(&mut harness, "#scroller", 200.0);
    assert_eq!(client_y(&harness, "#head"), 170.0);

    // Once its in-flow position is in view it scrolls with the content.
    scroll(&mut harness, "#scroller", 200.0);
    assert_eq!(client_y(&harness, "#head"), 100.0);
}

#[test]
fn left_sticks_when_scrolled_sideways() {
    let mut harness = harness(
        "<div id=scroller><div style='display: flex; width: 1000px; height: 50px'>\
         <div style='flex: none; width: 100px'></div>\
         <div id=head style='top: auto; left: 0; flex: none; width: 40px'></div>\
         </div></div>",
    );
    assert_eq!(client_xy(&harness, "#head").0, 100.0);

    let scroller = harness.node("#scroller");
    harness.base_mut().scroll_node_by(scroller, -300.0, 0.0);
    harness.pump();
    assert_eq!(client_xy(&harness, "#head"), (0.0, 0.0));
}

#[test]
fn sticks_in_the_viewport_when_the_page_scrolls() {
    let mut harness = header_in_page();
    assert_eq!(client_y(&harness, "#head"), 100.0);

    scroll_page(&mut harness, 50.0);
    assert_eq!(client_y(&harness, "#head"), 50.0);

    scroll_page(&mut harness, 450.0);
    assert_eq!(client_y(&harness, "#head"), 10.0);
}

#[test]
fn hit_testing_lands_on_the_stuck_position() {
    let mut harness = section_in_scroller("");
    let head = harness.node("#head");
    scroll(&mut harness, "#scroller", 300.0);

    assert_eq!(hit(&harness, 100.0, 25.0), Some(head));
    assert_ne!(hit(&harness, 100.0, 35.0), Some(head));

    // In the page scroller. `hit` takes document coordinates: the header is stuck 10px
    // below the top of a viewport scrolled by 500px.
    let mut harness = header_in_page();
    let head = harness.node("#head");
    scroll_page(&mut harness, 500.0);
    assert_eq!(hit(&harness, 100.0, 525.0), Some(head));
    assert_ne!(hit(&harness, 100.0, 505.0), Some(head));
    assert_ne!(
        hit(&harness, 100.0, 115.0),
        Some(head),
        "not at its in-flow place"
    );
}

#[test]
fn children_move_with_the_stuck_box() {
    let mut harness = section_in_scroller("");
    let action = harness.node("#action");
    scroll(&mut harness, "#scroller", 300.0);

    assert_eq!(client_xy(&harness, "#action"), (0.0, 0.0));
    assert_eq!(hit(&harness, 20.0, 10.0), Some(action));
}

#[test]
fn is_painted_where_it_sticks() {
    let mut harness = section_in_scroller("");
    let buffer = render(&mut harness);
    assert!(is_green(&buffer, 100, 125), "in flow, 100px down");
    assert!(!is_green(&buffer, 100, 25));

    scroll(&mut harness, "#scroller", 300.0);
    let buffer = render(&mut harness);
    assert!(
        is_green(&buffer, 100, 25),
        "stuck to the top of the scroller"
    );
    assert!(!is_green(&buffer, 100, 35));

    let mut harness = header_in_page();
    scroll_page(&mut harness, 500.0);
    let buffer = render(&mut harness);
    assert!(
        is_green(&buffer, 100, 25),
        "stuck 10px below the top of the page"
    );
    assert!(!is_green(&buffer, 100, 5));
}

#[test]
fn a_positioned_child_of_a_stuck_box_is_painted_and_hit_with_it() {
    // The badge is hoisted into the root stacking context for painting; its position
    // there includes the shift of its sticky ancestor.
    let mut harness = harness(
        "<div id=scroller>         <div style='height: 100px'></div>         <div id=head style='background: transparent'>         <i style='position: absolute; left: 150px; top: 0; width: 20px; height: 20px;          z-index: 2; background: rgb(0, 128, 0)'></i></div>         <div style='height: 1000px'></div>         </div>",
    );
    scroll(&mut harness, "#scroller", 300.0);

    let buffer = render(&mut harness);
    assert!(is_green(&buffer, 160, 10), "the badge follows the header");
    assert!(!is_green(&buffer, 100, 10));
    assert!(!is_green(&buffer, 160, 30));
}

#[test]
fn stops_sticking_when_it_is_no_longer_sticky() {
    let mut harness = section_in_scroller("");
    let head = harness.node("#head");
    scroll(&mut harness, "#scroller", 300.0);
    assert_eq!(client_y(&harness, "#head"), 0.0);

    {
        let mut doc = harness.base_mut();
        doc.mutate().set_style_property(head, "position", "static");
    }
    harness.pump();
    assert_eq!(client_y(&harness, "#head"), -200.0);

    {
        let mut doc = harness.base_mut();
        doc.mutate().set_style_property(head, "position", "sticky");
    }
    harness.pump();
    assert_eq!(client_y(&harness, "#head"), 0.0);
}

#[test]
fn scrolling_after_the_sticky_box_was_removed_is_safe() {
    let mut harness = section_in_scroller("");
    let head = harness.node("#head");
    scroll(&mut harness, "#scroller", 300.0);
    {
        let mut doc = harness.base_mut();
        doc.mutate().remove_and_drop_node(head);
    }
    // No layout in between: the scroll write itself refreshes the sticky boxes.
    let scroller = harness.node("#scroller");
    harness.base_mut().scroll_node_by(scroller, 0.0, -50.0);
    harness.pump();
    scroll(&mut harness, "#scroller", 50.0);
}

#[test]
fn does_not_follow_the_page_inside_a_fixed_box() {
    // The fixed panel does not move when the page scrolls, so nothing in it is ever
    // scrolled past the top of the viewport.
    let mut harness = harness(
        "<div style='position: fixed; top: 50px; left: 0; width: 100px; height: 200px'>\
         <div style='height: 20px'></div>\
         <div id=head></div>\
         </div>\
         <div style='height: 3000px'></div>",
    );
    assert_eq!(client_y(&harness, "#head"), 70.0);
    scroll_page(&mut harness, 500.0);
    assert_eq!(client_y(&harness, "#head"), 70.0);
}

#[test]
fn nested_sticky_boxes_stick_together() {
    // A sticky section header inside a sticky toolbar's container: the inner box is
    // measured from where the outer one is drawn.
    let mut harness = harness(
        "<div id=scroller>\
         <div style='height: 50px'></div>\
         <div id=outer style='position: sticky; top: 0; height: 60px'>\
         <div style='height: 30px'></div>\
         <div id=head style='height: 30px'></div>\
         </div>\
         <div style='height: 1000px'></div>\
         </div>",
    );
    scroll(&mut harness, "#scroller", 400.0);
    assert_eq!(client_y(&harness, "#outer"), 0.0);
    assert_eq!(client_y(&harness, "#head"), 30.0);
}
