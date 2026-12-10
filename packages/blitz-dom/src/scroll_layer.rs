//! Scrolling a scroller whose content is drawn in a layer of its own.
//!
//! A scroll moves the last frame's pixels where what is under the scroller's content
//! looks the same everywhere (`scroll_shift.rs`). Over anything else (a page whose
//! transparent scroller lies over a patterned, animated backdrop) every frame of a scroll
//! painted the whole scroller and what is beneath it again. A renderer that draws in layers
//! (`anyrender`'s `WindowRenderer::render_layered`) keeps the content in a texture of its
//! own: a scroll moves that texture and paints the strip it uncovers, and the window is
//! drawn from it and from a texture of what is beneath, painted only where that changed.
//!
//! One scroller has the layer at a time: the last that scrolled and can have it. It can when
//! the frame drawn in layers is exactly the frame drawn whole: the content reaches what is
//! beneath it only through its transparency. So the scroller is a positioned stacking
//! context (everything inside it is painted while it is, and nothing inside it escapes to be
//! painted later), without rounded corners or inset shadows; nothing from it up fades,
//! filters, blends, masks or clips it to a shape; and nothing inside it is fixed to the
//! viewport, blends with what is behind it, or filters it where the renderer draws backdrop
//! filters.

use kurbo::Rect;

use crate::{BaseDocument, NodeId};

/// A frame of the layered scroller (see [`BaseDocument::take_scroll_layer`]). Rectangles
/// are in whole device pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollLayerFrame {
    /// The layered scroller
    pub node: NodeId,
    /// Where its content shows, in the window: its scrollport, cut to what clips it
    pub port: Rect,
    /// How far its content moved since the last frame
    pub shift: (i32, i32),
    /// The layer starts afresh: everything in it and beneath it is painted
    pub reset: bool,
    /// What changed beneath the content, in the window
    pub beneath: Vec<Rect>,
    /// What changed in the content after the move, from the port's top left
    pub layer: Vec<Rect>,
    /// What changed in the window: everything above, and the port when the content moved
    pub window: Vec<Rect>,
    /// What the frame paints, in the window: what changed beneath, the layer's damage there,
    /// and what is painted over the port where the window composites it again
    pub paint: Vec<Rect>,
}

/// The layered scroller, from frame to frame.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScrollLayerState {
    /// Whether the renderer draws in layers
    pub(crate) drawn: bool,
    /// The scroller with the layer, and its port when last drawn
    pub(crate) active: Option<(NodeId, Rect)>,
    /// The next frame's, once worked out by `take_paint_damage`
    pub(crate) frame: Option<ScrollLayerFrame>,
}

impl BaseDocument {
    /// Tell the document whether the renderer draws frames in layers (`anyrender`'s
    /// `WindowRenderer::draws_layers`). Until told, it assumes it does not.
    pub fn set_scroll_layers_drawn(&mut self, drawn: bool) {
        let layers = &mut self.paint_damage.layers;
        if layers.drawn != drawn {
            layers.drawn = drawn;
            layers.active = None;
            self.paint_damage.full = true;
        }
    }

    /// The scroller whose content is drawn in a layer of its own, if any: paint marks
    /// where its content begins and ends (`PaintScene::begin_layer_content`).
    pub fn scroll_layer_node(&self) -> Option<NodeId> {
        self.paint_damage.layers.active.map(|(node, _)| node)
    }

    /// How the next frame draws the layered scroller (with `take_paint_damage`, whose
    /// damage is then the window's): `None` when no scroller is layered.
    pub fn take_scroll_layer(&mut self) -> Option<ScrollLayerFrame> {
        self.paint_damage.layers.frame.take()
    }

    /// Whether `scroller`'s content can be drawn in a layer of its own (see the module).
    pub(crate) fn scroll_layer_allowed(&self, scroller: NodeId) -> bool {
        if !self.paint_damage.layers.drawn || self.view_transition.is_some() {
            return false;
        }
        let Some(node) = self.get_node(scroller) else {
            return false;
        };
        if !node.flags.is_in_document() || node.stacking_context.is_none() {
            return false;
        }
        let Some(style) = node.primary_styles() else {
            return false;
        };
        if style.get_box().position == style::computed_values::position::T::Static {
            return false;
        }
        let border = style.get_border();
        let rounded = [
            &border.border_top_left_radius,
            &border.border_top_right_radius,
            &border.border_bottom_left_radius,
            &border.border_bottom_right_radius,
        ]
        .iter()
        .any(|radius| {
            !style::Zero::is_zero(&radius.0.width.0) || !style::Zero::is_zero(&radius.0.height.0)
        });
        if rounded
            || style
                .get_effects()
                .box_shadow
                .0
                .iter()
                .any(|shadow| shadow.inset)
        {
            return false;
        }
        drop(style);
        // From the scroller up: nothing that composites what it contains
        let mut current = Some(scroller);
        while let Some(id) = current {
            let Some(node) = self.get_node(id) else {
                return false;
            };
            if let Some(style) = node.primary_styles() {
                let effects = style.get_effects();
                let svg = style.get_svg();
                if effects.opacity < 1.0
                    || !effects.filter.0.is_empty()
                    || !effects.backdrop_filter.0.is_empty()
                    || effects.mix_blend_mode != style::computed_values::mix_blend_mode::T::Normal
                    || svg
                        .mask_image
                        .0
                        .iter()
                        .any(|image| !matches!(image, style::values::computed::Image::None))
                    || !matches!(
                        svg.clip_path,
                        style::values::generics::basic_shape::GenericClipPath::None
                    )
                {
                    return false;
                }
            }
            current = node.parent;
        }
        // Inside it: nothing fixed, nothing that composites with what is behind it (a
        // backdrop filter only where the renderer draws them: one that does not draws the
        // same frame either way)
        let backdrops_drawn = self.paint_damage.backdrops_drawn;
        let inside = &self.nodes[scroller];
        let mut stack: Vec<NodeId> = inside.children.iter().copied().collect();
        stack.extend(inside.anonymous_blocks.iter().copied());
        stack.extend(inside.before());
        stack.extend(inside.after());
        while let Some(id) = stack.pop() {
            let Some(node) = self.get_node(id) else {
                continue;
            };
            if let Some(style) = node.primary_styles() {
                let effects = style.get_effects();
                if style.get_box().position == style::computed_values::position::T::Fixed
                    || effects.mix_blend_mode != style::computed_values::mix_blend_mode::T::Normal
                    || backdrops_drawn && !effects.backdrop_filter.0.is_empty()
                {
                    return false;
                }
            }
            stack.extend(node.children.iter().copied());
            stack.extend(node.anonymous_blocks.iter().copied());
            stack.extend(node.before());
            stack.extend(node.after());
        }
        self.scrollport_on_screen(scroller).is_some()
    }

    /// The layered scroller's port, in whole device pixels.
    pub(crate) fn scroll_layer_port(&self, scroller: NodeId) -> Option<Rect> {
        let port = self.scrollport_on_screen(scroller)?;
        // The whole pixels inside it (`plan_scroll_shift` paints the edges that cut through
        // pixels again; here the layer is drawn inside its scroller's clip, edges and all)
        let port = Rect::new(
            port.x0.floor(),
            port.y0.floor(),
            port.x1.ceil(),
            port.y1.ceil(),
        );
        (port.width() >= 1.0 && port.height() >= 1.0).then_some(port)
    }

    /// The move, in whole device pixels, of `scroller`'s content from `old` to its offset now
    /// (as the pixels of a scroll move: see `plan_scroll_shift`).
    pub(crate) fn scroll_move(&self, scroller: NodeId, old: crate::Point<f64>) -> (i32, i32) {
        let scale = self.viewport.scale_f64();
        let Some(node) = self.get_node(scroller) else {
            return (0, 0);
        };
        let new = *node.scroll_offset();
        (
            ((old.x * scale).round() - (new.x * scale).round()) as i32,
            ((old.y * scale).round() - (new.y * scale).round()) as i32,
        )
    }
}

/// The strips of a port of `size` that a move of the content by (`dx`, `dy`) uncovers, from
/// the port's top left.
pub(crate) fn uncovered(size: (f64, f64), (dx, dy): (i32, i32)) -> Vec<Rect> {
    let (width, height) = size;
    let (dx, dy) = (f64::from(dx), f64::from(dy));
    let mut strips = Vec::new();
    if dy > 0.0 {
        strips.push(Rect::new(0.0, 0.0, width, dy.min(height)));
    } else if dy < 0.0 {
        strips.push(Rect::new(0.0, (height + dy).max(0.0), width, height));
    }
    if dx > 0.0 {
        strips.push(Rect::new(0.0, 0.0, dx.min(width), height));
    } else if dx < 0.0 {
        strips.push(Rect::new((width + dx).max(0.0), 0.0, width, height));
    }
    strips
}

impl BaseDocument {
    /// The layered scroller after a frame painted whole: it starts afresh, or loses its
    /// layer if it can no longer have one.
    pub(crate) fn layer_after_full(&mut self) {
        let Some((node, _)) = self.paint_damage.layers.active else {
            return;
        };
        match self
            .scroll_layer_port(node)
            .filter(|_| self.scroll_layer_allowed(node))
        {
            Some(port) => {
                self.paint_damage.layers.active = Some((node, port));
                self.paint_damage.layers.frame = Some(ScrollLayerFrame {
                    node,
                    port,
                    shift: (0, 0),
                    reset: true,
                    beneath: Vec::new(),
                    layer: Vec::new(),
                    window: Vec::new(),
                    paint: Vec::new(),
                });
            }
            None => self.paint_damage.layers.active = None,
        }
    }

    /// The layered scroller's frame, given the window's damage `rects` (whole pixels) and
    /// the move of its content since the last frame. Returns the window's damage, `None`
    /// for the whole window (the layer starts afresh, or is gone).
    pub(crate) fn plan_layer_frame(
        &mut self,
        rects: Vec<Rect>,
        moved: (i32, i32),
        mut reset: bool,
    ) -> Option<Vec<Rect>> {
        let Some((node, last_port)) = self.paint_damage.layers.active else {
            return Some(rects);
        };
        let Some(port) = self
            .scroll_layer_port(node)
            .filter(|_| self.scroll_layer_allowed(node))
        else {
            // Gone, or no longer to be layered: the window is painted whole, without it
            self.paint_damage.layers.active = None;
            return None;
        };
        reset |= port != last_port;
        self.paint_damage.layers.active = Some((node, port));
        if reset {
            self.paint_damage.layers.frame = Some(ScrollLayerFrame {
                node,
                port,
                shift: (0, 0),
                reset: true,
                beneath: Vec::new(),
                layer: Vec::new(),
                window: Vec::new(),
                paint: Vec::new(),
            });
            return None;
        }
        let origin = port.origin().to_vec2();
        let bounds = Rect::new(0.0, 0.0, port.width(), port.height());
        let mut layer = uncovered((port.width(), port.height()), moved);
        // What changed in the content: where it was (carried by the move) and where it is
        let shift = kurbo::Vec2::new(f64::from(moved.0), f64::from(moved.1));
        for rect in &rects {
            for at in [*rect, *rect + shift] {
                let inside = (at - origin).intersect(bounds);
                if inside.width() > 0.0 && inside.height() > 0.0 {
                    layer.push(inside.expand());
                }
            }
        }
        let mut window = rects.clone();
        let mut paint: Vec<Rect> = rects
            .iter()
            .copied()
            .chain(layer.iter().map(|rect| *rect + origin))
            .collect();
        if moved != (0, 0) {
            // The whole port is composited again: what is painted over it is painted again
            window.push(port);
            paint.extend(self.painted_over(node, port));
        } else {
            window.extend(layer.iter().map(|rect| *rect + origin));
        }
        if window.is_empty() {
            return Some(window);
        }
        self.paint_damage.layers.frame = Some(ScrollLayerFrame {
            node,
            port,
            shift: moved,
            reset: false,
            beneath: rects,
            layer,
            window: window.clone(),
            paint,
        });
        Some(window)
    }

    /// Where, inside `port`, what is painted after `scroller` starts painting and is not
    /// inside it (an overlay, the scroller's own scrollbars) is painted over the port.
    fn painted_over(&self, scroller: NodeId, port: Rect) -> Vec<Rect> {
        let Some(order) = self
            .get_node(scroller)
            .and_then(|node| node.try_layout_data())
            .and_then(|data| data.paint_order)
        else {
            // Its order unknown: everything over the port may be
            return vec![port];
        };
        let mut over: Vec<Rect> = self
            .scrollport_on_screen(scroller)
            .map(|own| self.scrollbar_strips(scroller, own.expand()))
            .unwrap_or_default();
        for (id, node) in self.nodes.iter() {
            let Some(data) = node.try_layout_data() else {
                continue;
            };
            let Some(painted) = data.paint_bounds else {
                continue;
            };
            let inside = painted.intersect(port);
            if inside.width() <= 0.0 || inside.height() <= 0.0 {
                continue;
            }
            // Unknown, or painted after the scroller began, and not part of it
            if data.paint_order.is_some_and(|painted| painted <= order)
                || self.scrolls_with(id, scroller).is_some()
            {
                continue;
            }
            over.push(inside.expand());
        }
        over
    }
}
