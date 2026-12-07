//! A box moved by a transform is hit where it is drawn, not where it was laid out.

use blitz_test_harness::{Harness, HarnessOptions};

#[test]
fn a_centred_fixed_box_is_hit_where_it_is_drawn() {
    let harness = Harness::from_html_with(
        r#"<html><body style="margin:0">
            <div id="scrim" style="position:fixed; inset:0; background:gray">
              <div id="panel" style="position:fixed; top:50%; left:50%; width:100px; height:80px;
                                     transform:translate(-50%, -50%); background:white">
                <button id="b" style="margin:10px">B</button>
              </div>
            </div>
        </body></html>"#,
        HarnessOptions {
            width: 400,
            height: 400,
            ..Default::default()
        },
    );
    // Drawn at 150..250 x 160..240.
    let panel = harness.node("#panel");
    let hit = harness.hit_node(200.0, 200.0);
    assert_eq!(hit, panel, "the drawn centre of the panel");
    let b = harness.node("#b");
    assert_eq!(
        harness.hit_node(165.0, 175.0),
        b,
        "the button in the drawn panel"
    );
    // Where the panel was laid out before its transform: the scrim.
    assert_eq!(harness.hit_node(290.0, 270.0), harness.node("#scrim"));
}

fn hit_panel(panel_style: &str, layer: bool) -> bool {
    let inner = format!(
        r#"<div id="scrim" style="position:fixed; inset:0; background:gray">
              <div id="panel" style="position:fixed; top:50%; left:50%; width:100px; height:80px;
                                     transform:translate(-50%, -50%); background:white; {panel_style}">
                <button id="b" style="margin:10px">B</button>
              </div>
            </div>"#
    );
    let html = if layer {
        format!(
            r#"<html><body style="margin:0"><div id="layer" popover="manual">{inner}</div></body></html>"#
        )
    } else {
        format!(r#"<html><body style="margin:0">{inner}</body></html>"#)
    };
    let mut harness = Harness::from_html_with(
        &html,
        HarnessOptions {
            width: 400,
            height: 400,
            ..Default::default()
        },
    );
    if layer {
        let id = harness.node("#layer");
        harness.base_mut().show_popover(id);
        harness.pump();
    }
    harness.hit_node(200.0, 200.0) == harness.node("#panel")
}

#[test]
fn a_centred_panel_is_hit_in_a_layer_and_when_it_scrolls() {
    assert!(hit_panel("overflow-y:auto", false), "scrolling panel");
    assert!(hit_panel("", true), "in a popover layer");
    assert!(
        hit_panel("overflow-y:auto", true),
        "scrolling, in a popover layer"
    );
}

#[test]
fn a_button_in_a_translated_scrolling_panel_is_hit_where_it_is_drawn() {
    let harness = Harness::from_html_with(
        r#"<html><body style="margin:0">
            <div id="panel" style="position:fixed; top:50%; left:50%; width:100px; height:80px;
                                   overflow-y:auto; transform:translate(-50%, -50%); background:white">
              <button id="b" style="margin:10px; width:30px; height:20px">B</button>
            </div>
        </body></html>"#,
        HarnessOptions {
            width: 400,
            height: 400,
            ..Default::default()
        },
    );
    // The panel is drawn at 150..250 x 160..240, the button at 160..190 x 170..190: outside
    // where the panel was laid out (200..300 x 200..280).
    assert_eq!(harness.hit_node(170.0, 180.0), harness.node("#b"));
}

#[test]
fn a_fixed_panel_in_a_contained_layer_is_hit_where_it_is_drawn() {
    let harness = Harness::from_html_with(
        r#"<html><body style="margin:0">
            <div id="layer" style="position:fixed; top:100px; left:50px; width:300px; height:250px;
                                   overflow:hidden; contain:layout paint">
              <div id="scrim" style="position:fixed; inset:0; background:gray">
                <div id="panel" style="position:fixed; top:50%; left:50%; width:100px; height:80px;
                                       transform:translate(-50%, -50%); background:white"></div>
              </div>
            </div>
        </body></html>"#,
        HarnessOptions {
            width: 400,
            height: 400,
            ..Default::default()
        },
    );
    // The layer contains fixed boxes: the panel is centred in it, drawn at
    // 150..250 x 185..265.
    let panel = harness.node("#panel");
    let drawn = harness.base().get_client_bounding_rect(panel).unwrap();
    assert_eq!((drawn.x, drawn.y), (150.0, 185.0), "drawn at {drawn:?}");
    assert_eq!(harness.hit_node(200.0, 225.0), panel);
}

#[test]
fn a_fixed_panel_in_a_z_indexed_scrim_in_a_contained_layer_is_hit() {
    let harness = Harness::from_html_with(
        r#"<html><body style="margin:0">
            <div id="layer" style="position:fixed; top:100px; left:50px; width:300px; height:250px;
                                   overflow:hidden; contain:layout paint">
              <div id="scrim" style="position:fixed; inset:0; z-index:40; background:gray">
                <div id="panel" style="position:fixed; top:50%; left:50%; width:100px; height:80px;
                                       transform:translate(-50%, -50%); background:white"></div>
              </div>
            </div>
        </body></html>"#,
        HarnessOptions {
            width: 400,
            height: 400,
            ..Default::default()
        },
    );
    assert_eq!(harness.hit_node(200.0, 225.0), harness.node("#panel"));
}

#[test]
fn a_fixed_panel_in_a_z_indexed_fixed_scrim_is_hit() {
    let harness = Harness::from_html_with(
        r#"<html><body style="margin:0">
              <div id="scrim" style="position:fixed; inset:0; z-index:40; background:gray">
                <div id="panel" style="position:fixed; top:150px; left:150px; width:100px; height:80px; background:white"></div>
              </div>
        </body></html>"#,
        HarnessOptions {
            width: 400,
            height: 400,
            ..Default::default()
        },
    );
    assert_eq!(harness.hit_node(200.0, 190.0), harness.node("#panel"));
}

fn pixel(html: &str, x: usize, y: usize) -> [u8; 3] {
    use anyrender::render_to_buffer;
    use anyrender_vello_cpu::VelloCpuImageRenderer;
    let mut harness = Harness::from_html_with(
        html,
        HarnessOptions {
            width: 200,
            height: 200,
            ..Default::default()
        },
    );
    harness.pump();
    let mut doc = harness.base_mut();
    let buffer = render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| blitz_paint::paint_scene(scene, &mut doc, 1.0, 200, 200, 0, 0),
        200,
        200,
    );
    let i = (y * 200 + x) * 4;
    [buffer[i], buffer[i + 1], buffer[i + 2]]
}

#[test]
fn a_fixed_panel_is_painted_above_its_z_indexed_scrim() {
    let html = r#"<html><body style="margin:0">
          <div style="position:fixed; inset:0; z-index:40; background:rgb(128,128,128)">
            <div style="position:fixed; left:50px; top:50px; width:100px; height:100px; background:rgb(255,255,255)"></div>
          </div>
        </body></html>"#;
    assert_eq!(pixel(html, 100, 100), [255, 255, 255]);
    assert_eq!(pixel(html, 10, 10), [128, 128, 128]);
}

#[test]
fn an_absolute_box_fades_with_the_box_it_is_in() {
    // Its containing block is the relative box outside the faded one, but it is inside
    // the faded one's stacking context, and fades with it.
    let html = r#"<html><body style="margin:0; background:rgb(255,255,255)">
          <div style="position:relative; width:200px; height:200px">
            <div style="opacity:0.5">
              <div style="position:absolute; left:0; top:0; width:100px; height:100px; background:rgb(0,0,0)"></div>
            </div>
          </div>
        </body></html>"#;
    let [r, _, _] = pixel(html, 50, 50);
    assert!(
        (120..=135).contains(&r),
        "half-faded black over white, got {r}"
    );
}
