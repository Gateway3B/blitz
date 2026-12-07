//! CSS Scroll Snap: a scroll container with `scroll-snap-type` comes to rest with one of
//! its snap areas (descendants with `scroll-snap-align`) aligned in its scrollport.
//!
//! A touch pan is where snapping matters, so that is where it happens: when the finger
//! lifts, the fling it would start is followed to where it would stop, the snap position
//! nearest that is chosen, and the scroller glides there, starting at the finger's speed
//! and slowing to a stop. A slow release glides to the nearest position. `scroll-snap-stop:
//! always` keeps a fling from passing an area. `proximity` snaps only near a position.
//!
//! A wheel scrolls in steps with no gesture end, so a snap container it moved snaps to
//! the nearest position once the wheel has been still for [`WHEEL_SETTLE_MS`].
//!
//! Not yet: snapping after keyboard scrolls, after programmatic scrolls and layout
//! changes, `scroll-padding` and `scroll-margin`, and the viewport as a snap container
//! (snapping on the root element).

use style::values::computed::Overflow;
use style::values::specified::box_::{
    ScrollSnapAlignKeyword, ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness,
};
use stylo_taffy::CopyStyleGetters;

use crate::scrolling::{FlingState, ScrollAnimationState, ScrollTarget, ScrollToState};
use crate::util::Point;
use crate::{BaseDocument, NodeId};

/// How far a fling travels for each px/ms of velocity: the sum of its per-frame steps
/// (velocity × 0.95 each 60 Hz frame, see `resolve_scroll_animation`).
const FLING_DISTANCE_MS: f64 = 0.95 / 0.003;

/// How long a glide onto a snap position takes when the finger lifts without a fling,
/// and the bounds for one after a fling, in milliseconds. A glide after a fling starts at
/// the fling's speed (a cubic ease-out over `d` at speed `v` takes `3d / v`), but takes no
/// longer than `GLIDE_MS` plus a millisecond a pixel: a slow release would otherwise
/// crawl into place.
const GLIDE_MS: f64 = 250.0;
const SHORTEST_GLIDE_MS: f64 = 120.0;
const LONGEST_GLIDE_MS: f64 = 1200.0;

/// How long the wheel must be still before the container it scrolled snaps.
pub(crate) const WHEEL_SETTLE_MS: f64 = 150.0;

/// How near (as a share of the scrollport) a `proximity` snap container must come to a
/// snap position to snap to it.
const PROXIMITY: f64 = 0.3;

/// One way a scroller can rest on one axis: the scroll offset, and whether a fling may
/// pass it.
#[derive(Clone, Copy, Debug)]
struct SnapPosition {
    offset: f64,
    stop: bool,
}

impl BaseDocument {
    /// A touch pan started on `target` has ended, and would start `fling`. Snaps the
    /// scroller it moved if that is a snap container, and returns whether it did (the
    /// fling is then not started).
    pub(crate) fn snap_after_pan(&mut self, target: NodeId, fling: Option<&FlingState>) -> bool {
        let Some(scroller) = self.panned_scroller(target) else {
            return false;
        };
        let (current, min, max) = self.scroll_state(ScrollTarget::Node(scroller), false);
        let velocity = fling.map_or(Point::ZERO, |fling| Point {
            x: fling.x_velocity,
            y: fling.y_velocity,
        });
        // A fling's velocity moves the content: the offset goes the other way.
        let projected = Point {
            x: (current.x - velocity.x * FLING_DISTANCE_MS).clamp(min.x, max.x),
            y: (current.y - velocity.y * FLING_DISTANCE_MS).clamp(min.y, max.y),
        };
        let Some(end) = self.snap_destination(scroller, current, projected) else {
            return false;
        };

        let distance = ((end.x - current.x).powi(2) + (end.y - current.y).powi(2)).sqrt();
        let speed = (velocity.x.powi(2) + velocity.y.powi(2)).sqrt();
        if distance < 0.25 {
            if end != current {
                self.write_scroll_offset(ScrollTarget::Node(scroller), end);
            }
            // The scroll has ended where it is: say so.
            self.track_scroll(ScrollTarget::Node(scroller));
            self.shell_provider.request_redraw();
            return true;
        }
        let duration = if speed > 0.0 {
            let longest = (GLIDE_MS + distance).min(LONGEST_GLIDE_MS);
            (3.0 * distance / speed).clamp(SHORTEST_GLIDE_MS, longest)
        } else {
            GLIDE_MS
        };
        let start_time = self.clock_ms();
        self.scroll_animation = ScrollAnimationState::ScrollTo(ScrollToState {
            target: ScrollTarget::Node(scroller),
            start: current,
            end,
            start_time,
            duration,
            ease_out: true,
        });
        self.track_scroll(ScrollTarget::Node(scroller));
        self.shell_provider.request_redraw();
        true
    }

    /// The wheel scrolled what is under `target`: if that is a snap container, it snaps
    /// once the wheel has been still for [`WHEEL_SETTLE_MS`].
    pub(crate) fn note_wheel_scroll(&mut self, target: NodeId) {
        let Some(scroller) = self.panned_scroller(target) else {
            return;
        };
        let snaps = self.nodes[scroller].primary_styles().is_some_and(|style| {
            style.get_box().scroll_snap_type.strictness() != ScrollSnapStrictness::None
        });
        if snaps {
            self.pending_wheel_snap = Some((scroller, self.clock_ms()));
        }
    }

    /// Snaps the container the wheel scrolled once the wheel has been still long enough,
    /// and keeps frames coming until then. Called before each frame's scroll animation.
    pub(crate) fn settle_wheel_snap(&mut self) {
        let Some((scroller, at)) = self.pending_wheel_snap else {
            return;
        };
        if self.clock_ms() - at < WHEEL_SETTLE_MS {
            self.shell_provider.request_redraw();
            return;
        }
        self.pending_wheel_snap = None;
        if self.nodes.get(scroller).is_some() {
            self.snap_after_pan(scroller, None);
        }
    }

    /// Where the snap container `scroller`, scrolled to `current` and heading for
    /// `projected`, should come to rest. `None` if it is not a snap container, or a
    /// `proximity` one with no position near.
    pub fn snap_destination(
        &self,
        scroller: NodeId,
        current: Point<f64>,
        projected: Point<f64>,
    ) -> Option<Point<f64>> {
        let node = self.nodes.get(scroller)?;
        let snap_type = node.primary_styles()?.get_box().scroll_snap_type;
        let strictness = snap_type.strictness();
        if strictness == ScrollSnapStrictness::None {
            return None;
        }
        let (snaps_x, snaps_y) = match snap_type.axis() {
            ScrollSnapAxis::X | ScrollSnapAxis::Inline => (true, false),
            ScrollSnapAxis::Y | ScrollSnapAxis::Block => (false, true),
            ScrollSnapAxis::Both => (true, true),
        };
        let (_, min, max) = self.scroll_state(ScrollTarget::Node(scroller), false);
        let port = Point {
            x: node.client_width() as f64,
            y: node.client_height() as f64,
        };
        let (positions_x, positions_y) = self.snap_positions(scroller, current, port);

        let choose =
            |positions: &[SnapPosition], from: f64, to: f64, port: f64, lo: f64, hi: f64| {
                // A position that stops flings, between here and where the fling would end,
                // is where it ends.
                let (low, high) = if to >= from { (from, to) } else { (to, from) };
                let stop = positions
                    .iter()
                    .filter(|p| p.stop && p.offset > low + 0.5 && p.offset < high - 0.5)
                    .min_by(|a, b| (a.offset - from).abs().total_cmp(&(b.offset - from).abs()));
                let nearest = stop.or_else(|| {
                    positions
                        .iter()
                        .min_by(|a, b| (a.offset - to).abs().total_cmp(&(b.offset - to).abs()))
                })?;
                if strictness == ScrollSnapStrictness::Proximity
                    && (nearest.offset - to).abs() > port * PROXIMITY
                {
                    return None;
                }
                Some(nearest.offset.clamp(lo, hi))
            };

        let x = snaps_x
            .then(|| choose(&positions_x, current.x, projected.x, port.x, min.x, max.x))
            .flatten();
        let y = snaps_y
            .then(|| choose(&positions_y, current.y, projected.y, port.y, min.y, max.y))
            .flatten();
        if x.is_none() && y.is_none() {
            return None;
        }
        Some(Point {
            x: x.unwrap_or(projected.x),
            y: y.unwrap_or(projected.y),
        })
    }

    /// The scroll offsets on each axis at which an area of `scroller`'s is aligned as it
    /// asks, with `scroller` at `current` and a scrollport of `port`.
    fn snap_positions(
        &self,
        scroller: NodeId,
        current: Point<f64>,
        port: Point<f64>,
    ) -> (Vec<SnapPosition>, Vec<SnapPosition>) {
        let node = &self.nodes[scroller];
        // Where the scrollport is drawn: `absolute_position` takes off the scroller's own
        // scroll offset, which moves its content, not the box.
        let own = node.scroll_offset();
        let at = node.absolute_position(own.x as f32, own.y as f32);
        let border = node.final_layout().border;
        let port_at = Point {
            x: (at.x + border.left) as f64,
            y: (at.y + border.top) as f64,
        };

        let mut xs = Vec::new();
        let mut ys = Vec::new();
        let mut stack: Vec<NodeId> = node.children.to_vec();
        while let Some(id) = stack.pop() {
            let child = &self.nodes[id];
            if !child.is_element() {
                continue;
            }
            let Some(style) = child.primary_styles() else {
                continue;
            };
            if style.get_box().display.is_none() {
                continue;
            }
            let align = style.get_box().scroll_snap_align;
            if align.block() != ScrollSnapAlignKeyword::None
                || align.inline() != ScrollSnapAlignKeyword::None
            {
                let stop = style.get_box().scroll_snap_stop == ScrollSnapStop::Always;
                let drawn = child.absolute_position(0.0, 0.0);
                let size = child.final_layout().size;
                // The area's start in the scroller's scroll coordinates.
                let start = Point {
                    x: current.x + drawn.x as f64 - port_at.x,
                    y: current.y + drawn.y as f64 - port_at.y,
                };
                let aligned = |keyword, start: f64, size: f64, port: f64| match keyword {
                    ScrollSnapAlignKeyword::None => None,
                    ScrollSnapAlignKeyword::Start => Some(start),
                    ScrollSnapAlignKeyword::End => Some(start + size - port),
                    ScrollSnapAlignKeyword::Center => Some(start + (size - port) / 2.0),
                };
                // Horizontal writing modes only: block is y, inline is x.
                if let Some(offset) = aligned(align.inline(), start.x, size.width as f64, port.x) {
                    xs.push(SnapPosition { offset, stop });
                }
                if let Some(offset) = aligned(align.block(), start.y, size.height as f64, port.y) {
                    ys.push(SnapPosition { offset, stop });
                }
            }
            // A nested scroll container's areas snap it, not this one.
            if !is_scroll_container(style.clone_overflow_x(), style.clone_overflow_y()) {
                stack.extend(child.children.iter().copied());
            }
        }
        (xs, ys)
    }

    /// The scroller a touch pan on `target` moved: the nearest scroll container, from
    /// `target` up, that has room to scroll. The root element (the viewport) is not one.
    fn panned_scroller(&self, target: NodeId) -> Option<NodeId> {
        let mut current = Some(target);
        while let Some(id) = current {
            let node = &self.nodes[id];
            if node.is_root_element() {
                return None;
            }
            // `overflow: hidden` has no user scrolling, so a pan passes it by.
            let user_scrolls = |overflow| matches!(overflow, Overflow::Auto | Overflow::Scroll);
            if let Some(style) = node.primary_styles()
                && (user_scrolls(style.clone_overflow_x())
                    || user_scrolls(style.clone_overflow_y()))
                && (node.scroll_height() > node.client_height()
                    || node.scroll_width() > node.client_width())
            {
                return Some(id);
            }
            current = node.parent;
        }
        None
    }
}

fn is_scroll_container(x: Overflow, y: Overflow) -> bool {
    let scrolls = |overflow| {
        matches!(
            overflow,
            Overflow::Auto | Overflow::Scroll | Overflow::Hidden
        )
    };
    scrolls(x) || scrolls(y)
}
