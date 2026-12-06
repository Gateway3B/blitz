//! The `popover` attribute and the top layer: a showing popover matches `:popover-open`, is
//! laid out against the viewport whatever its ancestors are, and is painted and hit-tested
//! above the rest of the document, in the order the popovers were shown.

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{CopyStyleGetters, NodeId, qual_name};
use blitz_test_harness::{Harness, HarnessOptions};
use keyboard_types::{Key, NamedKey};

const WIDTH: u32 = 400;
const HEIGHT: u32 = 300;

fn harness(html: &str) -> Harness {
    Harness::from_html_with(
        html,
        HarnessOptions {
            width: WIDTH,
            height: HEIGHT,
            ..Default::default()
        },
    )
}

fn show(h: &mut Harness, selector: &str) -> bool {
    let id = h.node(selector);
    let shown = h.base_mut().show_popover(id);
    h.pump();
    shown
}

fn hide(h: &mut Harness, selector: &str) -> bool {
    let id = h.node(selector);
    let hidden = h.base_mut().hide_popover(id);
    h.pump();
    hidden
}

fn is_open(h: &Harness, selector: &str) -> bool {
    let id = h.node(selector);
    h.base().is_popover_open(id)
}

fn has_box(h: &Harness, selector: &str) -> bool {
    let id = h.node(selector);
    let doc = h.base();
    let node = doc.get_node(id).unwrap();
    node.primary_styles()
        .is_some_and(|style| !style.clone_display().is_none())
}

/// The client rect of `selector` as `[x, y, width, height]`.
fn client_rect(h: &Harness, selector: &str) -> [f64; 4] {
    let id = h.node(selector);
    let rect = h.base().get_client_bounding_rect(id).unwrap();
    [rect.x, rect.y, rect.width, rect.height]
}

fn pixel(h: &mut Harness, x: u32, y: u32) -> [u8; 3] {
    let buffer = render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| blitz_paint::paint_scene(scene, &mut h.base_mut(), 1.0, WIDTH, HEIGHT, 0, 0),
        WIDTH,
        HEIGHT,
    );
    let idx = ((y * WIDTH + x) * 4) as usize;
    [buffer[idx], buffer[idx + 1], buffer[idx + 2]]
}

fn hit(h: &Harness, x: f32, y: f32) -> NodeId {
    h.hit_node(x, y)
}

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];

/// A page whose popover is as badly placed as it can be: inside a box that clips, is
/// transformed, is a query container and a stacking context, with a later sibling above it.
const TRAPPED: &str = r#"<html><head><style>
    body { margin: 0 }
    #trap { overflow: hidden; transform: translateX(50px); container-type: inline-size;
            position: relative; z-index: 1; width: 100px; height: 100px; background: #00f }
    #above { position: absolute; left: 0; top: 0; width: 400px; height: 300px; z-index: 10;
             background: #0f0 }
    #p { inset: 0; width: auto; height: auto; margin: 0; border: 0; padding: 0;
         background: #f00 }
    #child { margin: 20px 0 0 30px; width: 60px; height: 40px }
</style></head><body>
    <div id="trap"><div id="p" popover="manual"><div id="child"></div></div></div>
    <div id="above"></div>
</body></html>"#;

#[test]
fn closed_popover_has_no_box_and_showing_gives_it_one() {
    let mut h = harness(
        r#"<html><head><style>
            body { margin: 0 }
            #p { border: 0; padding: 0 }
            #p:popover-open { width: 120px; height: 80px }
        </style></head><body><div id="p" popover>Hello</div><div id="plain">x</div></body></html>"#,
    );
    assert!(!has_box(&h, "#p"));
    assert!(!is_open(&h, "#p"));
    assert_eq!(h.query("#p:popover-open"), None);

    assert!(show(&mut h, "#p"));
    assert!(!show(&mut h, "#p"), "already showing");
    assert!(is_open(&h, "#p"));
    assert!(has_box(&h, "#p"));
    assert_eq!(h.query("#p:popover-open"), Some(h.node("#p")));
    // The author's `:popover-open` size, centred in the viewport by the UA sheet's
    // `position: fixed; inset: 0; margin: auto`.
    assert_eq!(client_rect(&h, "#p"), [140.0, 110.0, 120.0, 80.0]);
    assert_eq!(h.base().top_layer(), [h.node("#p")]);

    // An element without the attribute is not a popover.
    assert!(!show(&mut h, "#plain"));
    assert!(!is_open(&h, "#plain"));
}

#[test]
fn popover_escapes_its_ancestors() {
    let mut h = harness(TRAPPED);
    assert_eq!(pixel(&mut h, 200, 150), GREEN);
    assert_eq!(hit(&h, 300.0, 200.0), h.node("#above"));

    assert!(show(&mut h, "#p"));
    // Positioned against the viewport, not the transformed, clipping container.
    assert_eq!(client_rect(&h, "#p"), [0.0, 0.0, 400.0, 300.0]);
    // Painted above a later sibling with a higher z-index than its ancestor's.
    assert_eq!(pixel(&mut h, 200, 150), RED);
    assert_eq!(pixel(&mut h, 10, 290), RED);
    // And hit first.
    assert_eq!(hit(&h, 300.0, 200.0), h.node("#p"));
    assert_eq!(hit(&h, 40.0, 30.0), h.node("#child"));
    assert_eq!(client_rect(&h, "#child"), [30.0, 20.0, 60.0, 40.0]);
}

#[test]
fn hiding_restores_display_none_and_hit_testing() {
    let mut h = harness(TRAPPED);
    show(&mut h, "#p");
    assert!(hide(&mut h, "#p"));
    assert!(!hide(&mut h, "#p"), "already hidden");
    assert!(!has_box(&h, "#p"));
    assert!(h.base().top_layer().is_empty());
    assert_eq!(pixel(&mut h, 200, 150), GREEN);
    assert_eq!(hit(&h, 300.0, 200.0), h.node("#above"));

    // toggle_popover reports whether the popover is showing afterwards.
    let p = h.node("#p");
    assert!(h.base_mut().toggle_popover(p, None));
    assert!(h.base_mut().toggle_popover(p, Some(true)));
    assert!(!h.base_mut().toggle_popover(p, None));
    assert!(!h.base_mut().toggle_popover(p, Some(false)));
}

#[test]
fn popovers_paint_in_the_order_they_were_shown() {
    let mut h = harness(
        r#"<html><head><style>
            body { margin: 0 }
            [popover] { inset: 0; width: auto; height: auto; margin: 0; border: 0; padding: 0 }
            #a { background: #f00; z-index: 5 }
            #b { background: #00f }
        </style></head><body>
            <div id="a" popover="manual"></div><div id="b" popover="manual"></div>
        </body></html>"#,
    );
    show(&mut h, "#a");
    show(&mut h, "#b");
    assert_eq!(pixel(&mut h, 200, 150), BLUE);
    assert_eq!(hit(&h, 200.0, 150.0), h.node("#b"));

    // Shown again, the first one in the tree is the last one in the top layer.
    hide(&mut h, "#a");
    show(&mut h, "#a");
    assert_eq!(h.base().top_layer(), [h.node("#b"), h.node("#a")]);
    assert_eq!(pixel(&mut h, 200, 150), RED);
    assert_eq!(hit(&h, 200.0, 150.0), h.node("#a"));

    hide(&mut h, "#a");
    assert_eq!(pixel(&mut h, 200, 150), BLUE);
}

#[test]
fn removing_the_attribute_or_the_node_closes_the_popover() {
    let mut h = harness(TRAPPED);
    let p = h.node("#p");

    show(&mut h, "#p");
    h.base_mut()
        .mutate()
        .clear_attribute(p, qual_name!("popover"));
    h.pump();
    assert!(!h.base().is_popover_open(p));
    assert!(h.base().top_layer().is_empty());
    assert_eq!(h.query(":popover-open"), None);
    // No longer a popover at all: an ordinary block inside its clipping parent.
    assert_eq!(pixel(&mut h, 200, 150), GREEN);

    h.base_mut()
        .mutate()
        .set_attribute(p, qual_name!("popover"), "manual");
    h.pump();
    assert!(show(&mut h, "#p"));
    assert_eq!(pixel(&mut h, 200, 150), RED);
    h.base_mut().mutate().remove_node(p);
    h.pump();
    assert!(!h.base().is_popover_open(p));
    assert!(h.base().top_layer().is_empty());
    assert_eq!(pixel(&mut h, 200, 150), GREEN);
    assert_eq!(hit(&h, 300.0, 200.0), h.node("#above"));
}

#[test]
fn fixed_box_inside_a_popover_belongs_to_the_top_layer() {
    // The viewport contains a fixed box inside a popover, not the transformed ancestor of
    // the popover, and it is painted with the popover, above the rest of the page.
    let mut h = harness(
        r#"<html><head><style>
            body { margin: 0 }
            #trap { overflow: hidden; transform: translateX(50px); position: relative;
                    z-index: 1; width: 100px; height: 100px }
            #above { position: absolute; left: 0; top: 0; width: 400px; height: 300px;
                     z-index: 10; background: #0f0 }
            #p { inset: auto; left: 10px; top: 10px; width: 50px; height: 50px; margin: 0;
                 border: 0; padding: 0; overflow: visible; background: #f00 }
            #fixed { position: fixed; right: 0; bottom: 0; width: 80px; height: 60px;
                     background: #00f }
        </style></head><body>
            <div id="trap"><div id="p" popover="manual"><div id="fixed"></div></div></div>
            <div id="above"></div>
        </body></html>"#,
    );
    show(&mut h, "#p");
    assert_eq!(client_rect(&h, "#p"), [10.0, 10.0, 50.0, 50.0]);
    assert_eq!(client_rect(&h, "#fixed"), [320.0, 240.0, 80.0, 60.0]);
    assert_eq!(pixel(&mut h, 30, 30), RED);
    assert_eq!(pixel(&mut h, 360, 270), BLUE);
    assert_eq!(pixel(&mut h, 200, 150), GREEN);
    assert_eq!(hit(&h, 360.0, 270.0), h.node("#fixed"));
    assert_eq!(hit(&h, 200.0, 150.0), h.node("#above"));

    hide(&mut h, "#p");
    assert_eq!(pixel(&mut h, 360, 270), GREEN);
    assert_eq!(hit(&h, 360.0, 270.0), h.node("#above"));
}

#[test]
fn popover_stays_put_when_the_page_scrolls_and_scrolls_inside() {
    let mut h = harness(
        r#"<html><head><style>
            body { margin: 0 }
            #tall { height: 2000px }
            #p { inset: auto; left: 20px; top: 30px; width: 100px; height: 100px; margin: 0;
                 border: 0; padding: 0; overflow: auto; background: #f00 }
            #content { height: 500px }
        </style></head><body>
            <div id="tall"><div id="p" popover="manual"><div id="content"></div></div></div>
        </body></html>"#,
    );
    show(&mut h, "#p");
    let p = h.node("#p");

    // The wheel over the popover scrolls the popover, not the page.
    h.wheel_at(60.0, 80.0, 0.0, -40.0);
    assert_eq!(h.base().get_node(p).unwrap().scroll_offset().y, 40.0);
    assert_eq!(h.base().viewport_scroll().y, 0.0);
    assert_eq!(client_rect(&h, "#content"), [20.0, -10.0, 100.0, 500.0]);

    // A fixed popover does not move with the page. (Hit testing takes page coordinates.)
    h.wheel_at(300.0, 200.0, 0.0, -150.0);
    assert_eq!(h.base().viewport_scroll().y, 150.0);
    assert_eq!(client_rect(&h, "#content"), [20.0, -10.0, 100.0, 500.0]);
    assert_eq!(pixel(&mut h, 60, 80), RED);
    assert_eq!(hit(&h, 60.0, 80.0 + 150.0), h.node("#content"));
    assert_eq!(hit(&h, 60.0, 80.0), h.node("#tall"));
}

#[test]
fn top_layer_follows_the_viewport_and_later_changes() {
    let mut h = harness(TRAPPED);
    show(&mut h, "#p");

    // A size the root has been laid out at before, and one it has not.
    h.set_viewport_size(300, 200);
    h.pump();
    assert_eq!(client_rect(&h, "#p"), [0.0, 0.0, 300.0, 200.0]);
    h.set_viewport_size(WIDTH, HEIGHT);
    h.pump();
    assert_eq!(client_rect(&h, "#p"), [0.0, 0.0, 400.0, 300.0]);

    // A change elsewhere in the page, and one inside the popover.
    let (above, child) = (h.node("#above"), h.node("#child"));
    h.base_mut()
        .mutate()
        .set_attribute(above, qual_name!("style"), "width: 200px");
    h.pump();
    assert_eq!(client_rect(&h, "#p"), [0.0, 0.0, 400.0, 300.0]);
    assert_eq!(pixel(&mut h, 100, 150), RED);
    h.base_mut()
        .mutate()
        .set_attribute(child, qual_name!("style"), "margin-left: 100px");
    h.pump();
    assert_eq!(client_rect(&h, "#child"), [100.0, 20.0, 60.0, 40.0]);
    assert_eq!(hit(&h, 110.0, 30.0), child);
}

#[test]
fn showing_moves_a_box_that_was_already_displayed() {
    // An author rule can display a closed popover: it is then an ordinary fixed box, which
    // its transformed ancestor contains and clips. Showing it changes no style.
    let mut h = harness(&TRAPPED.replace("#p {", "#p { display: block;"));
    assert!(has_box(&h, "#p"));
    assert_eq!(client_rect(&h, "#p"), [50.0, 0.0, 100.0, 100.0]);
    assert_eq!(pixel(&mut h, 200, 150), GREEN);

    show(&mut h, "#p");
    assert_eq!(client_rect(&h, "#p"), [0.0, 0.0, 400.0, 300.0]);
    assert_eq!(pixel(&mut h, 200, 150), RED);

    hide(&mut h, "#p");
    assert_eq!(client_rect(&h, "#p"), [50.0, 0.0, 100.0, 100.0]);
    assert_eq!(pixel(&mut h, 200, 150), GREEN);
}

#[test]
fn popovers_inside_text_inside_popovers_and_under_the_root() {
    let mut h = harness(
        r#"<html><head><style>
            body { margin: 0 }
            #trap { transform: translateX(50px); overflow: hidden; width: 100px; height: 100px }
            [popover] { inset: auto; margin: 0; border: 0; padding: 0; width: 40px; height: 40px }
            #outer { left: 10px; top: 10px; transform: scale(1); background: #f00 }
            #inner { left: 100px; top: 100px; background: #00f }
            #inline { right: 0; bottom: 0; background: #0f0 }
        </style></head><body>
            <div id="trap">
                <div id="outer" popover="manual">o<div id="inner" popover="manual">i</div></div>
                <p>Some text <span id="inline" popover="manual">s</span> around it</p>
            </div>
        </body></html>"#,
    );
    // Shown before its parent popover is: no box yet.
    show(&mut h, "#inner");
    assert_ne!(pixel(&mut h, 120, 120), BLUE);
    show(&mut h, "#outer");
    show(&mut h, "#inline");
    assert_eq!(client_rect(&h, "#outer"), [10.0, 10.0, 40.0, 40.0]);
    // Not contained by the transformed popover it is inside.
    assert_eq!(client_rect(&h, "#inner"), [100.0, 100.0, 40.0, 40.0]);
    assert_eq!(client_rect(&h, "#inline"), [360.0, 260.0, 40.0, 40.0]);
    assert_eq!(pixel(&mut h, 30, 30), RED);
    assert_eq!(pixel(&mut h, 120, 120), BLUE);
    assert_eq!(pixel(&mut h, 380, 280), GREEN);
    assert_eq!(hit(&h, 120.0, 120.0), h.node("#inner"));

    // A popover that is a child of the root element, above the ones shown before it.
    let (html, inline) = (h.node("html"), h.node("#inline"));
    h.base_mut().mutate().append_children(html, &[inline]);
    h.pump();
    // Moved within the document it stays open (as with `moveBefore()` in a browser).
    assert!(h.base().is_popover_open(inline));
    assert_eq!(client_rect(&h, "#inline"), [360.0, 260.0, 40.0, 40.0]);
    assert_eq!(pixel(&mut h, 380, 280), GREEN);
    assert_eq!(hit(&h, 380.0, 280.0), inline);
}

const AUTO: &str = r#"<html><head><style>
    body { margin: 0 }
    [popover] { inset: auto; left: 0; top: 0; width: 100px; height: 100px; margin: 0;
                border: 0; padding: 0 }
    #b { left: 0; top: 0; width: 50px; height: 50px }
    #c { left: 200px }
    #m { left: 300px }
    button { position: absolute; top: 200px; width: 80px; height: 30px }
</style></head><body>
    <div id="a" popover><div id="b" popover="auto"></div></div>
    <div id="c" popover></div>
    <div id="m" popover="manual"></div>
    <button id="toggle" popovertarget="a" style="left: 0">Toggle</button>
    <button id="open-c" popovertarget="c" popovertargetaction="show" style="left: 100px">Show</button>
    <button id="close-m" popovertarget="m" popovertargetaction="hide" style="left: 200px">Hide</button>
</body></html>"#;

#[test]
fn auto_popovers_close_each_other_and_light_dismiss() {
    let mut h = harness(AUTO);
    show(&mut h, "#m");
    show(&mut h, "#a");
    // A popover inside an open one is its descendant: both stay.
    show(&mut h, "#b");
    assert!(is_open(&h, "#a") && is_open(&h, "#b"));

    // An unrelated `auto` popover closes them; `manual` ones are left alone.
    show(&mut h, "#c");
    assert!(!is_open(&h, "#a") && !is_open(&h, "#b"));
    assert!(is_open(&h, "#c") && is_open(&h, "#m"));

    // Hiding an `auto` popover hides the ones shown inside it.
    show(&mut h, "#a");
    show(&mut h, "#b");
    hide(&mut h, "#a");
    assert!(!is_open(&h, "#b"));

    // A press inside keeps it open, a press outside closes it. Escape closes the topmost.
    show(&mut h, "#a");
    show(&mut h, "#b");
    h.click_at(80.0, 80.0);
    assert!(is_open(&h, "#a") && !is_open(&h, "#b"));
    h.click_at(150.0, 150.0);
    assert!(!is_open(&h, "#a"));
    assert!(is_open(&h, "#m"));
    show(&mut h, "#a");
    show(&mut h, "#b");
    h.press(Key::Named(NamedKey::Escape));
    assert!(is_open(&h, "#a") && !is_open(&h, "#b"));
    h.press(Key::Named(NamedKey::Escape));
    assert!(!is_open(&h, "#a") && is_open(&h, "#m"));
}

#[test]
fn popovertarget_buttons_show_hide_and_toggle() {
    let mut h = harness(AUTO);
    h.click("#toggle");
    assert!(is_open(&h, "#a"));
    // Pressing the button of an open popover closes it rather than dismissing and
    // reopening it.
    h.click("#toggle");
    assert!(!is_open(&h, "#a"));

    h.click("#open-c");
    h.click("#open-c");
    assert!(is_open(&h, "#c"));

    show(&mut h, "#m");
    h.click("#close-m");
    assert!(!is_open(&h, "#m"));
    h.click("#close-m");
    assert!(!is_open(&h, "#m"));
}

mod dioxus {
    use std::rc::Rc;

    use blitz_test_harness::{Harness, HarnessOptions};
    use dioxus_core::prelude::*;
    use dioxus_native_dom::NodeHandle;
    use dioxus_vdom::VirtualDom;

    /// What g3-ui does: an overlay layer that is a manual popover, shown and hidden from
    /// Rust, holding the overlays.
    fn app() -> Element {
        let mut layer = use_signal(|| None::<Rc<MountedData>>);
        let mut clicks = use_signal(|| 0);
        let handle = move || {
            let mounted = layer().unwrap();
            mounted.downcast::<NodeHandle>().unwrap().clone()
        };
        rsx! {
            style {
                "body {{ margin: 0 }}
                #page {{ position: relative; z-index: 1; overflow: hidden; transform: translateX(0);
                         width: 400px; height: 300px }}
                #layer[popover] {{ position: fixed; inset: 0; width: auto; height: auto;
                    margin: 0; padding: 0; border: 0; background: transparent;
                    pointer-events: none }}
                #sheet {{ position: fixed; left: 0; right: 0; bottom: 0; height: 100px;
                    pointer-events: auto }}
                button {{ width: 100px; height: 40px }}"
            }
            div { id: "page",
                button { id: "open", onclick: move |_| { handle().show_popover(); }, "Open" }
                div {
                    id: "layer",
                    "popover": "manual",
                    onmounted: move |event| layer.set(Some(event.data())),
                    div { id: "sheet",
                        button { id: "inside", onclick: move |_| clicks += 1, "Count" }
                        button { id: "close", onclick: move |_| { handle().hide_popover(); }, "Close" }
                    }
                }
            }
            div { id: "state",
                "{clicks} {layer().is_some_and(|l| l.downcast::<NodeHandle>().unwrap().is_popover_open())}"
            }
        }
    }

    #[test]
    fn click_inside_a_popover_shown_from_rust_reaches_its_handler() {
        let mut h = Harness::from_vdom(
            VirtualDom::new(app),
            HarnessOptions {
                width: 400,
                height: 300,
                ..Default::default()
            },
        );
        let layer = h.node("#layer");
        assert!(!h.base().is_popover_open(layer));

        h.click("#open");
        assert!(h.base().is_popover_open(layer));
        assert_eq!(h.layout_rect("#sheet").y, 200.0);

        h.click("#inside");
        h.click("#inside");
        assert_eq!(h.text_content("#state"), "2 true");
        // The layer itself lets presses through to the page under it.
        assert_eq!(h.hit_node(300.0, 100.0), h.node("#page"));

        h.click("#close");
        assert!(!h.base().is_popover_open(layer));
    }
}

/// Counts how often the page asked to leave on the system's Back.
#[derive(Default)]
struct BackShell(std::sync::atomic::AtomicUsize);

impl blitz_traits::shell::ShellProvider for BackShell {
    fn leave_on_back(&self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

#[test]
fn back_closes_the_topmost_auto_popover_and_then_leaves() {
    let mut h = harness(r#"<div id="a" popover>A</div>"#);
    let shell = std::sync::Arc::new(BackShell::default());
    h.base_mut().set_shell_provider(shell.clone());
    let left = || shell.0.load(std::sync::atomic::Ordering::Relaxed);

    show(&mut h, "#a");
    h.press(Key::Named(NamedKey::BrowserBack));
    assert!(!is_open(&h, "#a"));
    assert_eq!(left(), 0);

    h.press(Key::Named(NamedKey::BrowserBack));
    assert_eq!(left(), 1);
}
