//! Scrolling by moving the last frame's pixels instead of painting them again.
//!
//! A scroll moves everything inside a scroller by the same whole number of device
//! pixels (paint snaps the offset, see `blitz-paint`'s `snap_scroll`). A renderer that
//! keeps the last frame can move that part of it (`anyrender`'s
//! `WindowRenderer::shift_kept`), and the frame then paints only what the move uncovered
//! and what lies over the scroller without scrolling with it: its scrollbars, a sticky
//! or fixed box inside it, anything drawn over it. A list scrolled 30 px a frame paints a
//! 30 px strip instead of the whole screen.
//!
//! The move is exact only when what is under the scroller's content looks the same
//! everywhere: the backgrounds between the content and the nearest opaque one have no
//! images, and nothing on the way blends, filters, masks or scales. Otherwise, or when
//! something inside the scroller also changed, the scroller is damaged whole, as before.

use kurbo::Rect;
use style::Zero;
use style::computed_values::position::T as PositionProperty;
use style::values::computed::Overflow;
use stylo_taffy::CopyStyleGetters;

use crate::{BaseDocument, NodeId, Point};

/// A move of part of the last frame for a scroll: the scrollport, in device pixels from
/// the viewport's top left, and how far its content moved, in whole device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollShift {
    pub rect: Rect,
    pub dx: i32,
    pub dy: i32,
}

/// How far from a scroller's edges its overlay scrollbars draw, in CSS pixels (a thumb
/// of 10 and a margin of 2, with room to spare).
const SCROLLBAR_REACH: f64 = 14.0;

impl BaseDocument {
    /// `node_id` scrolled from `old` (its offset when last painted).
    pub(crate) fn note_scrolled(&mut self, node_id: NodeId, old: Point<f64>) {
        let scrolled = &mut self.paint_damage.scrolled;
        if !scrolled.iter().any(|(id, _)| *id == node_id) {
            scrolled.push((node_id, old));
        }
    }

    /// The move the next frame can make for the scroll since the last one, if any (taken
    /// by `take_paint_damage`). A shell whose renderer cannot make it damages `rect`.
    pub fn take_scroll_shift(&mut self) -> Option<ScrollShift> {
        self.paint_damage.shift.take()
    }

    /// The scrollport of `node_id` on screen, in device pixels from the viewport's top
    /// left, cut to the boxes that clip it and to the viewport; `None` if anything between
    /// it and the page scales, rotates or skews it.
    pub(crate) fn scrollport_on_screen(&self, node_id: NodeId) -> Option<Rect> {
        self.scrollport_on_screen_unclipped(node_id)
            .map(|(port, _)| port)
    }

    /// [`scrollport_on_screen`](Self::scrollport_on_screen), and the scrollport on screen
    /// before anything clips it.
    fn scrollport_on_screen_unclipped(&self, node_id: NodeId) -> Option<(Rect, Rect)> {
        let scale = self.viewport.scale_f64();
        let mut rect: Option<Rect> = None;
        let mut own: Option<Rect> = None;
        let mut current = Some(node_id);
        while let Some(id) = current {
            let node = self.get_node(id)?;
            let clips = id == node_id || {
                let (x, y) = crate::paint_damage::clipped_axes(node);
                x || y
            };
            if clips && node.try_layout_data().is_some() {
                let (pos, box_layout) = self.physical_unrounded_geometry(id);
                let transform = self.css_transform_to_page(id);
                let [a, b, c, d, ..] = transform.as_coeffs();
                if a != 1.0 || b != 0.0 || c != 0.0 || d != 1.0 {
                    return None;
                }
                let x0 = pos.x as f64 + node.scroll_offset().x + box_layout.border.left as f64;
                let y0 = pos.y as f64 + node.scroll_offset().y + box_layout.border.top as f64;
                let x1 = pos.x as f64 + node.scroll_offset().x + box_layout.size.width as f64
                    - box_layout.border.right as f64;
                let y1 = pos.y as f64 + node.scroll_offset().y + box_layout.size.height as f64
                    - box_layout.border.bottom as f64;
                let page = transform.transform_rect_bbox(Rect::new(x0, y0, x1, y1));
                let scroll = self.client_scroll_offset(node);
                let port = Rect::new(
                    (page.x0 - scroll.x) * scale,
                    (page.y0 - scroll.y) * scale,
                    (page.x1 - scroll.x) * scale,
                    (page.y1 - scroll.y) * scale,
                );
                // Where paint clipped the scroller's own content, on whole pixels, when
                // it is close to the layout's (paint places boxes at rounded positions)
                let port = match self.paint_damage.scrollports.get(&id) {
                    Some(painted)
                        if id == node_id
                            && [
                                painted.x0 - port.x0,
                                painted.y0 - port.y0,
                                painted.x1 - port.x1,
                                painted.y1 - port.y1,
                            ]
                            .iter()
                            .all(|d| d.abs() <= scale) =>
                    {
                        *painted
                    }
                    _ => port,
                };
                own.get_or_insert(port);
                rect = Some(match rect {
                    Some(rect) => rect.intersect(port),
                    None => port,
                });
            }
            // A fixed box is clipped by the viewport, not by what holds it in the tree
            if node.is_viewport_anchored() && id != node_id {
                break;
            }
            current = node.parent;
        }
        let (width, height) = self.viewport.window_size;
        let rect = rect?.intersect(Rect::new(0.0, 0.0, width as f64, height as f64));
        (rect.width() > 0.0 && rect.height() > 0.0).then_some((rect, own?))
    }

    /// Whether what is under `scroller`'s content looks the same everywhere, and nothing
    /// from it up blends, filters or masks: the conditions for moving its pixels.
    fn scroll_shift_allowed(&self, scroller: NodeId) -> bool {
        if self.view_transition.is_some() {
            return false;
        }
        let mut background_found = false;
        let mut current = Some(scroller);
        while let Some(id) = current {
            let Some(node) = self.get_node(id) else {
                return false;
            };
            let Some(style) = node.primary_styles() else {
                current = node.parent;
                continue;
            };
            let effects = style.get_effects();
            if effects.opacity < 1.0
                || !effects.filter.0.is_empty()
                || !effects.backdrop_filter.0.is_empty()
                || effects.mix_blend_mode != style::computed_values::mix_blend_mode::T::Normal
                || !style.get_svg().mask_image.0.is_empty()
                    && style
                        .get_svg()
                        .mask_image
                        .0
                        .iter()
                        .any(|image| !matches!(image, style::values::computed::Image::None))
                || !matches!(
                    style.get_svg().clip_path,
                    style::values::generics::basic_shape::GenericClipPath::None
                )
            {
                return false;
            }
            if !background_found {
                let background = style.get_background();
                if background
                    .background_image
                    .0
                    .iter()
                    .any(|image| !matches!(image, style::values::computed::Image::None))
                {
                    return false;
                }
                // The scroller's own inset shadows and rounded corners stay put
                if id == scroller {
                    let border = style.get_border();
                    let rounded = [
                        &border.border_top_left_radius,
                        &border.border_top_right_radius,
                        &border.border_bottom_left_radius,
                        &border.border_bottom_right_radius,
                    ]
                    .iter()
                    .any(|radius| !radius.0.width.0.is_zero() || !radius.0.height.0.is_zero());
                    let inset_shadow = effects.box_shadow.0.iter().any(|shadow| shadow.inset);
                    if rounded || inset_shadow {
                        return false;
                    }
                }
                let color = background
                    .background_color
                    .resolve_to_absolute(&style.get_inherited_text().color);
                background_found = color.alpha >= 1.0;
            }
            current = node.parent;
        }
        true
    }

    /// `node_id` or its nearest ancestor with a box of its own (an inline element or a text
    /// node is painted by it).
    fn layout_ancestor(&self, node_id: NodeId) -> Option<NodeId> {
        let mut current = Some(node_id);
        while let Some(id) = current {
            let node = self.get_node(id)?;
            if node.try_layout_data().is_some() {
                return Some(id);
            }
            current = node.parent;
        }
        None
    }

    /// Whether `node_id` is inside `scroller` and moves with its content: not stuck
    /// (`position: sticky`) or fixed to the viewport on the way. `None` if it is not
    /// inside it at all.
    pub(crate) fn scrolls_with(&self, node_id: NodeId, scroller: NodeId) -> Option<bool> {
        let mut moves = true;
        let mut current = Some(node_id);
        while let Some(id) = current {
            if id == scroller {
                return Some(moves);
            }
            let node = self.get_node(id)?;
            if let Some(style) = node.primary_styles()
                && matches!(
                    style.clone_position(),
                    PositionProperty::Sticky | PositionProperty::Fixed
                )
            {
                moves = false;
            }
            current = node.parent;
        }
        None
    }

    /// Work out the move for `scroller`, scrolled from `old`, and the damage that goes
    /// with it into `rects`. `false` if it cannot be moved (the caller damages it whole).
    pub(crate) fn plan_scroll_shift(
        &mut self,
        scroller: NodeId,
        old: Point<f64>,
        damaged: &[NodeId],
        rects: &mut Vec<Rect>,
    ) -> bool {
        if self.paint_damage.shift.is_some() || !self.scroll_shift_allowed(scroller) {
            return false;
        }
        // The scroller itself changed: its background or border may be under all of it
        if damaged.contains(&scroller) {
            return false;
        }
        let Some((port, own_port)) = self.scrollport_on_screen_unclipped(scroller) else {
            return false;
        };
        let scale = self.viewport.scale_f64();
        let Some(node) = self.get_node(scroller) else {
            return false;
        };
        let new = *node.scroll_offset();
        let dx = ((old.x * scale).round() - (new.x * scale).round()) as i32;
        let dy = ((old.y * scale).round() - (new.y * scale).round()) as i32;
        // Moved, in whole pixels; the edges of the port that fall inside a pixel are
        // painted again. Geometry summed in `f32` lands a hair off a whole pixel (325.00001):
        // that is the whole pixel.
        const NOISE: f64 = 1.0 / 64.0;
        let inner = Rect::new(
            (port.x0 - NOISE).ceil(),
            (port.y0 - NOISE).ceil(),
            (port.x1 + NOISE).floor(),
            (port.y1 + NOISE).floor(),
        );
        if inner.width() <= 0.0
            || inner.height() <= 0.0
            || dx.unsigned_abs() as f64 >= inner.width()
            || dy.unsigned_abs() as f64 >= inner.height()
        {
            return false;
        }
        let (dxf, dyf) = (dx as f64, dy as f64);
        // What the move uncovers
        if dy > 0 {
            rects.push(Rect::new(inner.x0, inner.y0, inner.x1, inner.y0 + dyf));
        } else if dy < 0 {
            rects.push(Rect::new(inner.x0, inner.y1 + dyf, inner.x1, inner.y1));
        }
        if dx > 0 {
            rects.push(Rect::new(inner.x0, inner.y0, inner.x0 + dxf, inner.y1));
        } else if dx < 0 {
            rects.push(Rect::new(inner.x1 + dxf, inner.y0, inner.x1, inner.y1));
        }
        // Edges that cut through pixels
        for edge in [
            Rect::new(port.x0, port.y0, inner.x0, port.y1),
            Rect::new(inner.x1, port.y0, port.x1, port.y1),
            Rect::new(port.x0, port.y0, port.x1, inner.y0),
            Rect::new(port.x0, inner.y1, port.x1, port.y1),
        ] {
            if edge.width() > NOISE && edge.height() > NOISE {
                rects.push(edge.expand());
            }
        }
        rects.extend(self.moved_scrollbar_thumbs(scroller, old, (dx, dy), own_port, inner));
        // Something inside it changed too (a row released from `:active` as the scroll
        // began): the caller damages where it was painted and where it is, and its old
        // pixels have moved with the rest, there too
        for &id in damaged {
            if self.scrolls_with(id, scroller) != Some(true) {
                continue;
            }
            let painted = self
                .layout_ancestor(id)
                .and_then(|id| self.get_node(id))
                .and_then(|node| node.try_layout_data())
                .and_then(|data| data.paint_bounds);
            if let Some(painted) = painted {
                let moved = (painted + kurbo::Vec2::new(dxf, dyf)).intersect(inner);
                if moved.area() > 0.0 {
                    rects.push(moved);
                }
            }
        }
        // What lies over the port without moving with its content
        let ancestors: Vec<NodeId> = {
            let mut ids = Vec::new();
            let mut current = self.get_node(scroller).and_then(|node| node.parent);
            while let Some(id) = current {
                ids.push(id);
                current = self.get_node(id).and_then(|node| node.parent);
            }
            ids
        };
        // An opaque background under the content that covers the whole port hides whatever
        // was painted before it there: a page's fixed backdrop beneath an opaque scroller is
        // not over it (it was taken for over it, and every scroll painted the whole window)
        let cover_order = std::iter::once(scroller)
            .chain(ancestors.iter().copied())
            .find_map(|id| {
                let node = self.get_node(id)?;
                let style = node.primary_styles()?;
                let background = style.get_background();
                let color = background
                    .background_color
                    .resolve_to_absolute(&style.get_inherited_text().color);
                (color.alpha >= 1.0).then_some(node)
            })
            .and_then(|node| {
                let data = node.try_layout_data()?;
                let covers = data.paint_bounds?.contains_rect(inner);
                covers.then_some(data.paint_order).flatten()
            });
        let mut over = Vec::new();
        for (id, node) in self.nodes.iter() {
            let Some(painted) = node.try_layout_data().and_then(|data| data.paint_bounds) else {
                continue;
            };
            // Touching it by a hair of float noise is not overlapping it
            let overlap = painted.intersect(inner);
            if id == scroller
                || ancestors.contains(&id)
                || overlap.width() <= NOISE
                || overlap.height() <= NOISE
            {
                continue;
            }
            let beneath = cover_order.is_some_and(|cover| {
                node.try_layout_data()
                    .and_then(|data| data.paint_order)
                    .is_some_and(|order| order < cover)
            });
            if beneath {
                continue;
            }
            // What it drew over the port moved with the pixels: it is painted again there
            // too (a header's shadow over the top of a list would otherwise be dragged down
            // the list as it scrolls up)
            let moved = (overlap + kurbo::Vec2::new(dxf, dyf)).intersect(inner);
            match self.scrolls_with(id, scroller) {
                Some(true) => {}
                // Stuck inside it: where it was, where that moved, and where it is now
                Some(false) => {
                    over.extend([overlap, moved]);
                    if let Some(now) = self.paint_extent(id) {
                        over.push(now.intersect(inner));
                    }
                }
                None => over.extend([overlap, moved]),
            }
        }
        rects.extend(over.into_iter().filter(|rect| rect.area() > 0.0));
        // Scrollers inside moved with the pixels: where they were painted is no more
        let moved: Vec<NodeId> = self
            .paint_damage
            .scrollports
            .keys()
            .copied()
            .filter(|&id| id != scroller && self.scrolls_with(id, scroller).is_some())
            .collect();
        for id in moved {
            self.paint_damage.scrollports.remove(&id);
        }
        self.paint_damage.shift = Some(ScrollShift {
            rect: inner,
            dx,
            dy,
        });
        true
    }

    /// Where `scroller`'s overlay scrollbar thumbs need drawing again after its content
    /// moved by `shift` from `old` (device pixels, inside `port`): where they are now, and
    /// where the move carried the old thumbs' pixels. `own_port` is the scrollport on
    /// screen before clipping, where the thumbs are placed.
    fn moved_scrollbar_thumbs(
        &self,
        scroller: NodeId,
        old: Point<f64>,
        shift: (i32, i32),
        own_port: Rect,
        port: Rect,
    ) -> Vec<Rect> {
        use taffy::AbsoluteAxis;
        let Some(node) = self.get_node(scroller) else {
            return Vec::new();
        };
        let scale = self.viewport.scale_f64();
        let local = node.scrollport();
        // The thumb's contrast stroke and antialiasing reach past its rectangle
        let reach = (2.0 * scale).ceil() + 1.0;
        let on_screen = |thumb: Rect| {
            Rect::new(
                own_port.x0 + (thumb.x0 - local.x0) * scale,
                own_port.y0 + (thumb.y0 - local.y0) * scale,
                own_port.x0 + (thumb.x1 - local.x0) * scale,
                own_port.y0 + (thumb.y1 - local.y0) * scale,
            )
            .inflate(reach, reach)
            .expand()
        };
        let moved = kurbo::Vec2::new(shift.0 as f64, shift.1 as f64);
        let mut rects = Vec::new();
        for axis in [AbsoluteAxis::Vertical, AbsoluteAxis::Horizontal] {
            if !node.wants_scrollbar(axis) {
                continue;
            }
            if let Some(thumb) = node.scrollbar_thumb(axis) {
                rects.push(on_screen(thumb).intersect(port));
            }
            if let Some(thumb) = node.scrollbar_thumb_at(axis, old) {
                rects.push((on_screen(thumb) + moved).intersect(port));
            }
        }
        rects.retain(|rect| rect.width() > 0.0 && rect.height() > 0.0);
        rects
    }

    /// Where `scroller`'s overlay scrollbars draw inside `port` (device pixels), on the
    /// axes it scrolls.
    pub(crate) fn scrollbar_strips(&self, scroller: NodeId, port: Rect) -> Vec<Rect> {
        let Some(node) = self.get_node(scroller) else {
            return Vec::new();
        };
        let Some(style) = node.primary_styles() else {
            return Vec::new();
        };
        let reach = (SCROLLBAR_REACH * self.viewport.scale_f64()).ceil();
        let scrolls = |overflow| matches!(overflow, Overflow::Auto | Overflow::Scroll);
        let mut strips = Vec::new();
        if scrolls(style.clone_overflow_y()) {
            strips.push(Rect::new(
                (port.x1 - reach).max(port.x0),
                port.y0,
                port.x1,
                port.y1,
            ));
        }
        if scrolls(style.clone_overflow_x()) {
            strips.push(Rect::new(
                port.x0,
                (port.y1 - reach).max(port.y0),
                port.x1,
                port.y1,
            ));
        }
        strips
    }
}
