//! Paint damage: a frame that paints only the damage the document reports, over the last
//! frame, must be exactly the frame that paints everything. Each case renders a frame,
//! changes the page, repaints only the damage on top of the old pixels, and compares every
//! pixel with a full repaint. It also checks the damage is small where it should be.

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{BaseDocument, NodeId, PaintDamage, ScrollBehavior};
use blitz_paint::{paint_scene, paint_scene_damaged};
use blitz_test_harness::{Harness, HarnessOptions};
use kurbo::Rect;

const SIZE: u32 = 200;

struct Frames {
    harness: Harness,
    scale: f64,
    /// The last frame, as the renderer kept it.
    pixels: Vec<u8>,
    /// The scroll move the last frame made, if any.
    last_shift: Option<blitz_dom::ScrollShift>,
}

/// What `shift_kept` does: move the pixels inside the shift's rectangle by its offset,
/// within the rectangle.
fn shift_pixels(pixels: &mut [u8], width: u32, height: u32, shift: blitz_dom::ScrollShift) {
    let old = pixels.to_vec();
    let (w, h) = (width as i64, height as i64);
    let r = shift.rect;
    let (x0, y0) = ((r.x0 as i64).clamp(0, w), (r.y0 as i64).clamp(0, h));
    let (x1, y1) = ((r.x1 as i64).clamp(0, w), (r.y1 as i64).clamp(0, h));
    let (dx, dy) = (shift.dx as i64, shift.dy as i64);
    for y in y0..y1 {
        for x in x0..x1 {
            let (sx, sy) = (x - dx, y - dy);
            if sx < x0 || sx >= x1 || sy < y0 || sy >= y1 {
                continue;
            }
            let to = ((y * w + x) * 4) as usize;
            let from = ((sy * w + sx) * 4) as usize;
            pixels[to..to + 4].copy_from_slice(&old[from..from + 4]);
        }
    }
}

fn render(doc: &mut BaseDocument, scale: f64, damage: Option<&[Rect]>) -> Vec<u8> {
    let (width, height) = doc.viewport().window_size;
    render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| paint_scene_damaged(scene, doc, scale, width, height, 0, 0, damage),
        width,
        height,
    )
}

impl Frames {
    fn new(body: &str) -> Self {
        Self::with_scale(body, 1.0)
    }

    fn with_scale(body: &str, scale: f32) -> Self {
        Self::with_options(
            body,
            HarnessOptions {
                width: SIZE,
                height: SIZE,
                scale,
                ..Default::default()
            },
        )
    }

    /// With inline `<svg>` rendered natively.
    fn native_svg(body: &str) -> Self {
        Self::with_options(
            body,
            HarnessOptions {
                width: SIZE,
                height: SIZE,
                native_svg: Some(true),
                ..Default::default()
            },
        )
    }

    fn with_options(body: &str, options: HarnessOptions) -> Self {
        let scale = options.scale;
        let mut harness = Harness::from_html_with(
            &format!(
                r#"<html><body style="margin:0; background:white; font: 16px sans-serif">{body}</body></html>"#
            ),
            options,
        );
        harness.pump();
        let pixels = {
            let mut doc = harness.base_mut();
            assert_eq!(
                doc.take_paint_damage(),
                PaintDamage::Full,
                "the first frame"
            );
            render(&mut doc, scale as f64, None)
        };
        Self {
            harness,
            scale: scale as f64,
            pixels,
            last_shift: None,
        }
    }

    fn node(&self, selector: &str) -> NodeId {
        self.harness.node(selector)
    }

    fn style(&mut self, selector: &str, name: &str, value: &str) {
        let id = self.node(selector);
        self.harness
            .base_mut()
            .mutate()
            .set_style_property(id, name, value);
    }

    /// Resolve and paint the next frame from its damage alone, check it against a full
    /// repaint, and return the damage.
    fn frame(&mut self) -> PaintDamage {
        self.harness.pump();
        let scale = self.scale;
        let mut doc = self.harness.base_mut();
        let damage = doc.take_paint_damage();
        let shift = doc.take_scroll_shift();
        self.last_shift = shift;
        let partial = match damage.rects() {
            None => render(&mut doc, scale, None),
            Some(rects) => {
                // The renderer moves a scroll's pixels (`shift_kept`), then clears each
                // rectangle and draws the scene over the kept frame.
                let painted = render(&mut doc, scale, Some(rects));
                let (width, height) = doc.viewport().window_size;
                let mut pixels = self.pixels.clone();
                if let Some(shift) = shift {
                    shift_pixels(&mut pixels, width, height, shift);
                }
                for rect in rects {
                    for y in rect.y0 as usize..rect.y1 as usize {
                        for x in rect.x0 as usize..rect.x1 as usize {
                            let i = (y * width as usize + x) * 4;
                            pixels[i..i + 4].copy_from_slice(&painted[i..i + 4]);
                        }
                    }
                }
                pixels
            }
        };
        let full = render(&mut doc, scale, None);
        let (width, _) = doc.viewport().window_size;
        let wrong: Vec<(usize, usize)> = (0..full.len() / 4)
            .filter(|i| full[i * 4..i * 4 + 4] != partial[i * 4..i * 4 + 4])
            .map(|i| (i % width as usize, i / width as usize))
            .collect();
        if let Some(&(x, y)) = wrong.first() {
            let (x0, x1) = (
                wrong.iter().map(|p| p.0).min(),
                wrong.iter().map(|p| p.0).max(),
            );
            let (y0, y1) = (
                wrong.iter().map(|p| p.1).min(),
                wrong.iter().map(|p| p.1).max(),
            );
            panic!(
                "{} pixels differ from a full repaint, first at ({x}, {y}), within x {x0:?}..{x1:?} y {y0:?}..{y1:?}; damage {damage:?}",
                wrong.len()
            );
        }
        self.pixels = full;
        damage
    }
}

/// The rectangle around the damage, failing on a full repaint or none.
fn rect(damage: PaintDamage) -> Rect {
    match damage.bounds() {
        Some(rect) => rect,
        None => panic!("expected damaged rectangles, got {damage:?}"),
    }
}

/// The damage's rectangles, failing on a full repaint or none.
fn rects(damage: PaintDamage) -> Vec<Rect> {
    match damage.rects() {
        Some(rects) if !rects.is_empty() => rects.to_vec(),
        _ => panic!("expected damaged rectangles, got {damage:?}"),
    }
}

#[test]
fn nothing_changed_paints_nothing() {
    let mut frames = Frames::new(r#"<div style="width:50px; height:50px; background:red"></div>"#);
    assert_eq!(frames.frame(), PaintDamage::None);
}

#[test]
fn a_colour_change_paints_only_its_box() {
    let mut frames = Frames::new(
        r#"<div id="a" style="width:40px; height:30px; background:red"></div>
           <div id="b" style="width:40px; height:30px; background:blue"></div>"#,
    );
    frames.style("#b", "background-color", "green");
    let damage = rect(frames.frame());
    assert!(
        damage.width() <= 46.0 && damage.height() <= 36.0,
        "{damage:?}"
    );
    assert!(damage.y0 >= 26.0, "{damage:?}");
}

#[test]
fn a_moved_box_paints_where_it_was_and_where_it_is() {
    let mut frames = Frames::new(
        r#"<div id="a" style="width:30px; height:30px; margin-left:10px; background:red"></div>
           <div style="width:30px; height:30px; background:blue"></div>"#,
    );
    frames.style("#a", "margin-left", "120px");
    let damage = rect(frames.frame());
    assert!(
        damage.x0 <= 10.0 && damage.x1 >= 150.0 && damage.height() <= 36.0,
        "{damage:?}"
    );
}

#[test]
fn a_box_that_grows_moves_what_follows() {
    let mut frames = Frames::new(
        r#"<div id="a" style="height:20px; background:red"></div>
           <div style="height:20px; background:blue"></div>
           <div style="height:20px; background:green"></div>"#,
    );
    frames.style("#a", "height", "50px");
    frames.frame();
}

#[test]
fn a_hidden_and_shown_box() {
    let mut frames = Frames::new(
        r#"<div style="position:relative; width:60px; height:60px">
             <div id="a" style="position:absolute; left:100px; top:100px; width:40px; height:40px; background:red"></div>
           </div>"#,
    );
    frames.style("#a", "display", "none");
    frames.frame();
    frames.style("#a", "display", "block");
    frames.frame();
}

#[test]
fn a_removed_box_outside_its_parent_is_painted_over() {
    let mut frames = Frames::new(
        r#"<div style="position:relative; width:20px; height:20px">
             <div><div id="a" style="position:absolute; left:120px; top:120px; width:40px; height:40px; background:red"></div></div>
           </div>"#,
    );
    let id = frames.node("#a");
    frames.harness.base_mut().mutate().remove_node(id);
    frames.frame();
}

#[test]
fn a_transform_and_its_shadow() {
    let mut frames = Frames::new(
        r#"<div id="a" style="margin:40px; width:40px; height:40px; background:red; box-shadow: 0 6px 12px rgba(0,0,0,0.5)"></div>"#,
    );
    frames.style("#a", "transform", "translateX(60px) rotate(20deg)");
    frames.frame();
    frames.style("#a", "box-shadow", "0 0 30px 10px black");
    frames.frame();
    frames.style("#a", "box-shadow", "none");
    frames.frame();
}

#[test]
fn a_parent_moving_a_child_with_a_shadow() {
    let mut frames = Frames::new(
        r#"<div id="p" style="margin:20px; width:60px">
             <div style="width:30px; height:30px; background:red; box-shadow: 20px 20px 10px blue"></div>
           </div>"#,
    );
    frames.style("#p", "margin-left", "100px");
    frames.frame();
}

#[test]
fn an_outline_and_opacity() {
    let mut frames = Frames::new(
        r#"<div id="a" style="margin:50px; width:40px; height:40px; background:red"></div>"#,
    );
    frames.style("#a", "outline", "8px solid blue");
    frames.frame();
    frames.style("#a", "opacity", "0.5");
    frames.frame();
}

#[test]
fn text_that_changes() {
    let mut frames = Frames::new(
        r#"<p style="margin:10px">Strokes: <span id="n">4</span> and some words after it</p>
           <p style="margin:10px">Another paragraph</p>"#,
    );
    let span = frames.node("#n");
    let text = frames.harness.base().get_node(span).unwrap().children[0];
    frames.harness.base_mut().mutate().set_node_text(text, "10");
    let damage = rect(frames.frame());
    // One line of text, and room for glyphs that reach past it.
    assert!(damage.height() <= 60.0, "{damage:?}");
}

#[test]
fn scrolling_a_box_paints_only_the_box() {
    let rows: String = (0..30)
        .map(|i| {
            format!(
                r#"<div style="height:20px; background:hsl({}, 70%, 60%)">{i}</div>"#,
                i * 12
            )
        })
        .collect();
    let mut frames = Frames::new(&format!(
        r#"<div style="height:20px">Above</div>
           <div id="s" style="height:100px; width:120px; overflow:auto">{rows}</div>
           <div style="height:20px">Below</div>"#
    ));
    let scroller = frames.node("#s");
    for y in [30.0, 75.0, 0.0] {
        frames
            .harness
            .base_mut()
            .scroll_to(scroller, 0.0, y, ScrollBehavior::Instant);
        let damage = rect(frames.frame());
        assert!(damage.y0 >= 16.0 && damage.y1 <= 124.0, "{damage:?}");
    }
}

#[test]
fn scrolling_the_page_paints_everything() {
    let mut frames =
        Frames::new(r#"<div style="height:1000px; background:linear-gradient(red, blue)"></div>"#);
    frames
        .harness
        .base_mut()
        .set_viewport_scroll(blitz_dom::util::Point { x: 0.0, y: 40.0 });
    assert_eq!(frames.frame(), PaintDamage::Full);
}

#[test]
fn at_twice_the_scale() {
    let mut frames = Frames::with_scale(
        r#"<div id="a" style="width:30px; height:20px; background:red"></div>
           <div id="b" style="width:30px; height:20px; margin-left:10px; background:blue; border-radius:6px"></div>"#,
        2.0,
    );
    frames.style("#b", "margin-left", "40px");
    frames.frame();
    frames.style("#a", "background-color", "green");
    let damage = rect(frames.frame());
    assert!(
        damage.width() <= 70.0 && damage.height() <= 50.0,
        "{damage:?}"
    );
}

#[test]
fn full_frames_still_record() {
    // A plain `paint_scene` (what every caller did before damage) records bounds too.
    let mut harness = Harness::from_html_with(
        r#"<div id="a" style="width:30px; height:30px; background:red"></div>"#,
        HarnessOptions {
            width: SIZE,
            height: SIZE,
            ..Default::default()
        },
    );
    harness.pump();
    let id = harness.node("#a");
    let mut doc = harness.base_mut();
    let _ = render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| paint_scene(scene, &mut doc, 1.0, SIZE, SIZE, 0, 0),
        SIZE,
        SIZE,
    );
    let bounds = doc.get_node(id).unwrap().paint_bounds();
    // The body's default 8px margin.
    assert_eq!(bounds, Some(Rect::new(8.0, 8.0, 38.0, 38.0)));
}

#[test]
fn z_index_fixed_and_sticky_boxes() {
    let rows: String = (0..20)
        .map(|i| {
            format!(
                r#"<div style="height:20px; background:hsl({}, 60%, 70%)">{i}</div>"#,
                i * 17
            )
        })
        .collect();
    let mut frames = Frames::new(&format!(
        r#"<div id="s" style="height:120px; overflow:auto; position:relative">
             <div style="position:sticky; top:0; height:20px; background:black; color:white; z-index:2">Head</div>
             {rows}
           </div>
           <div id="z" style="position:relative; z-index:5; margin-top:-40px; margin-left:60px; width:40px; height:40px; background:rgba(255,0,0,0.6)"></div>
           <div id="f" style="position:fixed; right:10px; bottom:10px; width:30px; height:30px; background:orange"></div>"#
    ));
    let scroller = frames.node("#s");
    for y in [25.0, 90.0] {
        frames
            .harness
            .base_mut()
            .scroll_to(scroller, 0.0, y, ScrollBehavior::Instant);
        frames.frame();
    }
    frames.style("#z", "margin-left", "120px");
    frames.frame();
    frames.style("#f", "right", "100px");
    frames.frame();
}

#[test]
fn typing_in_a_field() {
    let mut frames = Frames::new(
        r#"<input id="i" style="margin:20px; width:120px; font-size:16px">
           <div style="height:40px; background:blue"></div>"#,
    );
    frames.harness.click("#i");
    frames.frame();
    frames.harness.type_text("Birdie");
    let damage = rect(frames.frame());
    assert!(damage.height() <= 60.0, "{damage:?}");
    frames.harness.press(keyboard_types::Key::Named(
        keyboard_types::NamedKey::Backspace,
    ));
    frames.frame();
    frames.harness.press(keyboard_types::Key::Named(
        keyboard_types::NamedKey::ArrowLeft,
    ));
    frames.frame();
}

#[test]
fn hover_and_a_running_transition() {
    let mut frames = Frames::new(
        r#"<style>
             #b { width:60px; height:30px; margin:30px; background:rgb(200,0,0); transition: background-color 0.3s, transform 0.3s; }
             #b:hover { background:rgb(0,0,200); transform: translateX(40px) scale(1.2); }
           </style>
           <div id="b"></div>
           <div style="height:30px; background:green"></div>"#,
    );
    frames.harness.move_mouse_to(50.0, 40.0);
    frames.frame();
    for _ in 0..8 {
        frames.harness.tick(0.05);
        frames.frame();
    }
}

#[test]
fn a_wheel_whose_rows_tilt_as_it_scrolls() {
    let rows: String = (0..12)
        .map(|i| format!(r#"<div class="row">{i}: row</div>"#))
        .collect();
    let mut frames = Frames::new(&format!(
        r#"<style>
             #w {{ height:180px; width:150px; overflow-y:auto; scroll-snap-type: y mandatory; margin-left:20px }}
             .row {{ height:36px; line-height:36px; text-align:center; scroll-snap-align:center;
                     animation: tilt linear both; animation-timeline: view(); }}
             @keyframes tilt {{
               from {{ transform: perspective(300px) rotateX(60deg); opacity: 0.3 }}
               50% {{ transform: none; opacity: 1 }}
               to {{ transform: perspective(300px) rotateX(-60deg); opacity: 0.3 }}
             }}
           </style>
           <div id="w"><div style="height:72px"></div>{rows}<div style="height:72px"></div></div>"#
    ));
    let wheel = frames.node("#w");
    for y in [10.0, 36.0, 47.0, 108.0, 20.0] {
        frames
            .harness
            .base_mut()
            .scroll_to(wheel, 0.0, y, ScrollBehavior::Instant);
        let damage = rect(frames.frame());
        assert!(damage.x0 >= 5.0 && damage.x1 <= 185.0, "{damage:?}");
    }
}

#[test]
fn inline_backgrounds_markers_and_insertions() {
    let mut frames = Frames::new(
        r#"<ul id="l" style="margin:10px 0 0 40px; padding:0"><li>One</li><li id="two">Two</li></ul>
           <p style="margin:10px">Some <span id="s" style="background:yellow">marked</span> text</p>"#,
    );
    frames.style("#s", "background-color", "pink");
    frames.frame();
    frames.style("#two", "list-style-type", "square");
    frames.frame();
    let list = frames.node("#l");
    {
        let mut doc = frames.harness.base_mut();
        let mut mutator = doc.mutate();
        let li = mutator.create_element(blitz_dom::qual_name!("li"), vec![]);
        let text = mutator.create_text_node("Three");
        mutator.append_children(li, &[text]);
        mutator.append_children(list, &[li]);
    }
    frames.frame();
}

#[test]
fn selecting_text_paints_everything() {
    let mut frames = Frames::new(r#"<p id="p" style="margin:10px">Some words to select</p>"#);
    {
        let mut doc = frames.harness.base_mut();
        let p = doc.query_selector("#p").unwrap().unwrap();
        let text = doc.get_node(p).unwrap().children[0];
        doc.set_text_selection(text, 0, text, 4);
    }
    assert_eq!(frames.frame(), PaintDamage::Full);
}

#[test]
fn a_shadow_that_grows_then_moves_with_its_parent() {
    let mut frames = Frames::new(
        r#"<div id="p" style="margin:30px; width:60px">
             <div id="c" style="width:30px; height:30px; background:red; outline: 2px solid green"></div>
           </div>
           <div style="height:30px; background:blue"></div>"#,
    );
    frames.style("#c", "box-shadow", "25px 25px 15px black");
    frames.frame();
    frames.style("#c", "outline-width", "10px");
    frames.frame();
    frames.style("#c", "filter", "blur(4px)");
    frames.frame();
    frames.style("#p", "margin-left", "110px");
    frames.frame();
    frames.style("#p", "margin-left", "10px");
    frames.frame();
}

/// How many glyph runs a frame paints with `damage`.
fn glyph_runs(doc: &mut BaseDocument, damage: Option<&[Rect]>) -> usize {
    let (width, height) = doc.viewport().window_size;
    let mut scene = anyrender::recording::Scene::new();
    paint_scene_damaged(&mut scene, doc, 1.0, width, height, 0, 0, damage);
    scene
        .commands
        .iter()
        .filter(|command| matches!(command, anyrender::recording::RenderCommand::GlyphRun(_)))
        .count()
}

#[test]
fn boxes_away_from_the_damage_are_not_painted() {
    let rows: String = (0..20)
        .map(|i| format!(r#"<div id="r{i}" style="height:10px; font-size:8px">Row {i}</div>"#))
        .collect();
    let mut frames = Frames::new(&rows);
    let all = glyph_runs(&mut frames.harness.base_mut(), None);
    assert!(all >= 20, "{all}");
    frames.style("#r3", "color", "red");
    frames.harness.pump();
    let mut doc = frames.harness.base_mut();
    let damage = rect(doc.take_paint_damage());
    let painted = glyph_runs(&mut doc, Some(&[damage]));
    assert!(
        painted <= 4,
        "{painted} of {all} glyph runs painted for {damage:?}"
    );
}

#[test]
fn a_backdrop_filter_is_painted_again_only_when_its_backdrop_changes() {
    // A blurred panel at the top, two boxes: one far below it, one behind its edge.
    let mut frames = Frames::new(
        r#"<div id="panel" style="position:absolute; left:20px; top:10px; width:100px; height:60px; backdrop-filter: blur(4px); background: rgba(255,255,255,0.3)"></div>
           <div id="far" style="position:absolute; left:20px; top:150px; width:20px; height:20px; background:red"></div>
           <div id="behind" style="position:absolute; left:60px; top:40px; width:20px; height:20px; background:red"></div>"#,
    );

    // Away from the panel and the pixels its blur reads (12px around it): only the box.
    frames.style("#far", "background-color", "green");
    let damage = rect(frames.frame());
    assert!(damage.y0 >= 140.0 && damage.height() <= 30.0, "{damage:?}");

    // Behind it: the whole panel again, with the margin its blur reads.
    frames.style("#behind", "background-color", "green");
    let damage = rect(frames.frame());
    assert!(
        damage.x0 <= 20.0 - 12.0
            && damage.y0 <= 0.0
            && damage.x1 >= 120.0 + 12.0
            && damage.y1 >= 70.0 + 12.0,
        "{damage:?}"
    );
    assert!(damage.y1 < 140.0, "the far box stays out: {damage:?}");
}

#[test]
fn a_dash_moving_along_an_svg_path_paints_only_where_it_was_and_is() {
    // A short dash on a long path around a 200px `<svg>`, as an animated
    // `stroke-dashoffset` moves it: the damage is the dash, not the `<svg>`.
    let mut frames = Frames::native_svg(
        r#"<svg width="200" height="200" style="display:block">
             <rect x="80" y="80" width="40" height="40" fill="blue"/>
             <path id="p" d="M0 20 H200 V180 H0" fill="none" stroke="red" stroke-width="4"
                   stroke-dasharray="20 980"/>
           </svg>"#,
    );
    frames.style("#p", "stroke-dashoffset", "-10px");
    let damage = rect(frames.frame());
    assert!(
        damage.width() <= 44.0 && damage.height() <= 24.0,
        "{damage:?}"
    );

    // Round the corner and down the side: where it was and where it is, each on its own.
    frames.style("#p", "stroke-dashoffset", "-300px");
    let damage = rects(frames.frame());
    assert_eq!(damage.len(), 2, "{damage:?}");
    let area: f64 = damage.iter().map(|rect| rect.area()).sum();
    assert!(area <= 2.0 * 44.0 * 44.0, "{damage:?}");

    // Off the end of the path: only where it was.
    frames.style("#p", "stroke-dashoffset", "-700px");
    frames.frame();
}

#[test]
fn changes_spread_over_the_window_paint_around_each() {
    // Twelve small boxes in the corners and along the edges.
    let spots: String = [
        (2, 2), (90, 2), (180, 2), (2, 90), (180, 90), (2, 180),
        (90, 180), (180, 180), (45, 45), (135, 45), (45, 135), (135, 135),
    ]
    .iter()
    .enumerate()
    .map(|(i, (x, y))| {
        format!(
            r#"<div id="s{i}" style="position:absolute; left:{x}px; top:{y}px; width:10px; height:10px; background:red"></div>"#
        )
    })
    .collect();
    let mut frames = Frames::new(&spots);

    // Two far apart: two rectangles, not the window between them.
    frames.style("#s0", "background-color", "green");
    frames.style("#s7", "background-color", "green");
    let damage = rects(frames.frame());
    assert_eq!(damage.len(), 2, "{damage:?}");
    assert!(
        damage.iter().all(|rect| rect.area() <= 20.0 * 20.0),
        "{damage:?}"
    );

    // All twelve: joined down to at most eight, still far less than the window.
    for i in 0..12 {
        frames.style(&format!("#s{i}"), "background-color", "blue");
    }
    let damage = rects(frames.frame());
    assert!(damage.len() <= PaintDamage::MAX_RECTS, "{damage:?}");
    let area: f64 = damage.iter().map(|rect| rect.area()).sum();
    assert!(area < 0.5 * 200.0 * 200.0, "{area} {damage:?}");
}

#[test]
fn a_renderer_without_backdrop_filters_repaints_only_what_changed_behind_one() {
    let mut frames = Frames::new(
        r#"<div id="panel" style="position:absolute; left:20px; top:10px; width:100px; height:60px; backdrop-filter: blur(4px); background: rgba(255,255,255,0.3)"></div>
           <div id="behind" style="position:absolute; left:60px; top:40px; width:20px; height:20px; background:red"></div>"#,
    );
    frames.harness.base_mut().set_backdrop_filters_drawn(false);
    frames.style("#behind", "background-color", "green");
    let damage = rect(frames.frame());
    assert!(
        damage.width() <= 30.0 && damage.height() <= 30.0,
        "{damage:?}"
    );
}

#[test]
fn strokes_cut_to_the_damage_paint_the_same_pixels() {
    // Long strokes through the window, with sharp miter joins, square caps, round
    // dashes and a closed outline, around a small box that changes: each frame paints
    // only near the box, and only the pieces of each stroke that reach it.
    let mut frames = Frames::native_svg(
        r#"<svg width="200" height="200" style="display:block">
             <polyline points="0,95 60,95 64,60 70,130 76,60 82,130 200,105" fill="none"
                       stroke="black" stroke-width="5" stroke-linejoin="miter"
                       stroke-miterlimit="10" stroke-linecap="square"/>
             <path d="M0 120 H200 V20 H0" fill="none" stroke="green" stroke-width="6"
                   stroke-dasharray="7 5" stroke-dashoffset="3" stroke-linecap="round"/>
             <rect x="40" y="70" width="80" height="60" fill="none" stroke="purple"
                   stroke-width="4" stroke-linejoin="round"/>
           </svg>
           <div id="spot" style="position:absolute; left:66px; top:96px; width:12px; height:12px; background:red"></div>"#,
    );
    for colour in ["blue", "orange", "teal"] {
        frames.style("#spot", "background-color", colour);
        let damage = rect(frames.frame());
        assert!(damage.width() <= 24.0, "{damage:?}");
    }
    frames.style("#spot", "left", "150px");
    frames.frame();
    frames.style("#spot", "top", "14px");
    frames.frame();
}

/// A press on a button whose look does not change when pressed, hovered or focused
/// damages nothing: a frame drawn for it would show the same pixels and only delay the
/// one that answers the tap.
#[test]
fn a_press_that_changes_no_style_damages_nothing() {
    let mut frames = Frames::new(
        r#"<button id=b style="display:block; width:100px; height:40px; border:none;
                   background:rgb(40,90,120); outline:none">Go</button>"#,
    );
    frames.harness.touch_down(0, 50.0, 20.0);
    let damage = frames.frame();
    assert_eq!(damage, PaintDamage::None, "pressing: {damage:?}");
    frames.harness.touch_up(0, 50.0, 20.0);
    let damage = frames.frame();
    assert_eq!(damage, PaintDamage::None, "releasing: {damage:?}");
}

/// Tapping into a text field still paints its caret (and the field's focus ring), and
/// tapping a button after it takes them away: what focus draws is damaged where it shows.
#[test]
fn tapping_into_a_field_and_out_paints_the_caret() {
    let mut frames = Frames::new(
        r#"<input id=f style="display:block; width:150px; height:30px">
           <button id=b style="display:block; width:100px; height:40px; border:none;
                   background:rgb(40,90,120); outline:none">Go</button>"#,
    );
    frames.harness.tap("#f");
    assert_ne!(frames.frame(), PaintDamage::None, "the caret appears");
    frames.harness.tap("#b");
    assert_ne!(frames.frame(), PaintDamage::None, "the caret goes");
}

fn scroll_rows(count: usize) -> String {
    (0..count)
        .map(|i| {
            format!(
                r#"<div style="height:20px; background:hsl({}, 70%, 60%)">Row {i}</div>"#,
                i * 12
            )
        })
        .collect()
}

#[test]
fn a_scroll_moves_the_last_frame_and_paints_only_the_strip() {
    let mut frames = Frames::new(&format!(
        r#"<div style="height:20px">Above</div>
           <div id="s" style="height:120px; width:150px; overflow:auto">{}</div>"#,
        scroll_rows(40)
    ));
    let scroller = frames.node("#s");
    for (frame, y) in [30.0, 47.0, 20.0, 110.0].into_iter().enumerate() {
        frames
            .harness
            .base_mut()
            .scroll_to(scroller, 0.0, y, ScrollBehavior::Instant);
        let damage = frames.frame();
        let shift = frames.last_shift.expect("the scroll is a move");
        assert_eq!(shift.rect, Rect::new(0.0, 20.0, 150.0, 140.0));
        // The uncovered strip and the scrollbar thumb, where it is and where the move
        // carried it, not the whole box: with 2 px of slack around each, the 8 px of
        // "Above"'s text that reach in, and what joining nearby rectangles adds (64 x 64 at
        // most). The box is 18000.
        let damage = rects(damage.clone());
        let painted: f64 = damage.iter().map(|rect| rect.area()).sum();
        let thumbs = 2.0 * 19.0 * 40.0;
        let strip = (shift.dy.unsigned_abs() as f64 + 4.0) * 154.0
            + thumbs
            + 2.0 * 12.0 * 154.0
            + 64.0 * 64.0;
        assert!(painted <= strip, "{painted} > {strip}");
        // Once the scrollbar has appeared, its whole strip is not painted again while it
        // stays shown
        if frame > 0 {
            assert!(
                !damage
                    .iter()
                    .any(|rect| rect.x0 >= 130.0 && rect.height() >= 120.0),
                "{damage:?}"
            );
        }
    }
    // A move as tall as the box uncovers all of it: painted whole
    frames
        .harness
        .base_mut()
        .scroll_to(scroller, 0.0, 400.0, ScrollBehavior::Instant);
    frames.frame();
    assert!(frames.last_shift.is_none());
}

#[test]
fn a_scroll_at_a_fractional_scale_moves_by_whole_pixels() {
    let mut frames = Frames::with_scale(
        &format!(
            r#"<div style="height:13px">Above</div>
               <div id="s" style="height:70px; width:100px; overflow:auto">{}</div>"#,
            scroll_rows(30)
        ),
        1.5,
    );
    let scroller = frames.node("#s");
    for y in [10.0, 10.3, 33.7, 0.0] {
        frames
            .harness
            .base_mut()
            .scroll_to(scroller, 0.0, y, ScrollBehavior::Instant);
        frames.frame();
        assert!(frames.last_shift.is_some());
    }
}

#[test]
fn a_shadow_over_a_scroller_is_not_dragged_along_by_a_scroll() {
    // A header's shadow drawn over the top of a list: the move carries its pixels down
    // the list when it scrolls up, and they are painted again there.
    let mut frames = Frames::new(&format!(
        r#"<div id="s" style="height:120px; width:150px; overflow:auto">{}</div>
           <div style="position:absolute; top:0; left:0; width:150px; height:10px;
                       background:white; box-shadow:0 4px 6px black"></div>"#,
        scroll_rows(40)
    ));
    let scroller = frames.node("#s");
    for y in [80.0, 60.0, 37.0, 12.0, 50.0] {
        frames
            .harness
            .base_mut()
            .scroll_to(scroller, 0.0, y, ScrollBehavior::Instant);
        frames.frame();
        assert!(frames.last_shift.is_some());
    }
}

#[test]
fn a_scroller_with_edges_between_pixels_scrolls_exactly() {
    // At 1.5, a box 7 px from the left and 13 px down has its edges halfway through a
    // device pixel; paint snaps the scroller's clip to whole pixels. Each frame matches a
    // full repaint (`Frames::frame`).
    let mut frames = Frames::with_scale(
        &format!(
            r#"<div style="height:13px">Above</div>
               <div id="s" style="margin-left:7px; height:70px; width:101px; overflow:auto">{}</div>"#,
            scroll_rows(30)
        ),
        1.5,
    );
    let scroller = frames.node("#s");
    for y in [10.0, 20.0, 33.0, 12.0] {
        frames
            .harness
            .base_mut()
            .scroll_to(scroller, 0.0, y, ScrollBehavior::Instant);
        frames.frame();
        assert!(frames.last_shift.is_some());
    }
}

#[test]
fn a_scroll_over_a_background_image_or_under_opacity_is_painted_whole() {
    for style in [
        "background-image: linear-gradient(red, blue)",
        "opacity: 0.5",
        "border-radius: 8px",
    ] {
        let mut frames = Frames::new(&format!(
            r#"<div id="s" style="height:120px; width:150px; overflow:auto; {style}">{}</div>"#,
            scroll_rows(40)
        ));
        let scroller = frames.node("#s");
        frames
            .harness
            .base_mut()
            .scroll_to(scroller, 0.0, 33.0, ScrollBehavior::Instant);
        frames.frame();
        assert!(frames.last_shift.is_none(), "{style}");
    }
}

#[test]
fn rows_scrolling_under_an_overlay_and_beside_a_sticky_head() {
    let mut frames = Frames::new(&format!(
        r#"<div id="s" style="height:150px; width:160px; overflow:auto; position:relative">
             <div style="position:sticky; top:0; height:20px; background:black; color:white">Head</div>
             {}
           </div>
           <div style="position:absolute; left:40px; top:60px; width:60px; height:30px; background:rgba(0,0,255,0.5)"></div>"#,
        scroll_rows(40)
    ));
    let scroller = frames.node("#s");
    for y in [17.0, 64.0, 30.0] {
        frames
            .harness
            .base_mut()
            .scroll_to(scroller, 0.0, y, ScrollBehavior::Instant);
        frames.frame();
    }
}

#[test]
fn a_scroll_and_a_change_inside_it_in_one_frame() {
    let mut frames = Frames::new(&format!(
        r#"<div id="s" style="height:120px; width:150px; overflow:auto">
             <div id="first" style="height:20px; background:red">First</div>{}
           </div>"#,
        scroll_rows(40)
    ));
    let scroller = frames.node("#s");
    frames
        .harness
        .base_mut()
        .scroll_to(scroller, 0.0, 10.0, ScrollBehavior::Instant);
    frames.style("#first", "background-color", "green");
    frames.frame();
    // The move goes ahead: the row is painted again where it was, where the move took its
    // old pixels and where it is (`Frames::frame` compares every pixel with a full repaint)
    assert!(frames.last_shift.is_some());
}

#[test]
fn a_scroll_and_a_row_growing_inside_it_in_one_frame() {
    let mut frames = Frames::new(&format!(
        r#"<div id="s" style="height:120px; width:150px; overflow:auto">
             <div id="first" style="height:20px; background:red">First</div>{}
           </div>"#,
        scroll_rows(40)
    ));
    let scroller = frames.node("#s");
    for (y, height) in [(10.0, "35px"), (4.0, "12px"), (30.0, "20px")] {
        frames
            .harness
            .base_mut()
            .scroll_to(scroller, 0.0, y, ScrollBehavior::Instant);
        frames.style("#first", "height", height);
        frames.frame();
    }
}

#[test]
fn a_backdrop_beneath_an_opaque_scroller_is_not_painted_again() {
    // A page's fixed, patterned backdrop painted first, and an opaque scroller over it:
    // the backdrop is hidden wherever the scroller is, so a scroll moves the scroller's
    // pixels and paints the strip it uncovers, not the whole scroller again (every
    // scroll once repainted the whole window over such a backdrop).
    let mut frames = Frames::new(&format!(
        r#"<div style="position:fixed; inset:0;
                       background:repeating-linear-gradient(45deg, red 0 4px, blue 4px 8px)"></div>
           <div id="s" style="position:relative; z-index:1; height:120px; width:150px; overflow:auto;
                              background:white">{}</div>"#,
        scroll_rows(40)
    ));
    let scroller = frames.node("#s");
    for y in [30.0, 64.0, 12.0] {
        frames
            .harness
            .base_mut()
            .scroll_to(scroller, 0.0, y, ScrollBehavior::Instant);
        let damage = frames.frame();
        assert!(frames.last_shift.is_some());
        let painted: f64 = damage
            .rects()
            .expect("only some of the window")
            .iter()
            .map(|rect| rect.area())
            .sum();
        // The strip a scroll of at most 52 px uncovers, and the scrollbar's: well under
        // the 18,000 px of the whole scroller
        assert!(painted < 12_000.0, "{painted} {:?}", damage.rects());
    }
}

/// A transparent scroller over a patterned backdrop, as a page over its theme.
fn layered_page(extra: &str) -> Frames {
    Frames::new(&format!(
        r#"<div style="position:absolute; inset:0;
                       background:repeating-linear-gradient(45deg, red 0 4px, blue 4px 8px)"></div>
           <div style="{extra}">
             <div id="s" style="position:relative; z-index:1; height:120px; width:150px;
                                overflow:auto">{}</div>
           </div>"#,
        scroll_rows(40)
    ))
}

#[test]
fn a_transparent_scroller_scrolls_in_a_layer_of_its_own() {
    let mut frames = layered_page("");
    let scroller = frames.node("#s");
    frames.harness.base_mut().set_scroll_layers_drawn(true);
    // Telling the document paints everything once
    frames.frame();
    for (step, y) in [20.0, 52.0, 30.0].into_iter().enumerate() {
        let mut doc = frames.harness.base_mut();
        doc.scroll_to(scroller, 0.0, y, ScrollBehavior::Instant);
        drop(doc);
        frames.harness.pump();
        let mut doc = frames.harness.base_mut();
        let damage = doc.take_paint_damage();
        let layer = doc.take_scroll_layer().expect("the scroller is layered");
        assert_eq!(layer.node, scroller);
        if step == 0 {
            // Its first scroll starts the layer: everything is painted
            assert!(layer.reset);
            assert_eq!(damage, PaintDamage::Full);
            continue;
        }
        assert!(!layer.reset);
        let moved = [32, -22][step - 1];
        assert_eq!(layer.shift, (0, -moved), "step {step}");
        // The strip the move uncovers, from the port's top left
        let strip: f64 = layer.layer.iter().map(|rect| rect.height()).sum();
        assert_eq!(strip, f64::from(moved.abs()), "{:?}", layer.layer);
        // Nothing beneath changed; the window composites the port again
        assert!(layer.beneath.is_empty(), "{:?}", layer.beneath);
        assert!(layer.window.contains(&layer.port));
        assert!(doc.scroll_layer_node() == Some(scroller));
    }
}

#[test]
fn a_faded_scroller_is_not_layered() {
    // Its content would reach what is beneath it through the fade, not only its own
    // transparency: drawn in a layer it would not be the frame drawn whole
    let mut frames = layered_page("opacity:0.5");
    let scroller = frames.node("#s");
    frames.harness.base_mut().set_scroll_layers_drawn(true);
    frames.frame();
    frames
        .harness
        .base_mut()
        .scroll_to(scroller, 0.0, 30.0, ScrollBehavior::Instant);
    frames.frame();
    assert!(frames.harness.base_mut().take_scroll_layer().is_none());
    assert!(frames.harness.base_mut().scroll_layer_node().is_none());
}
