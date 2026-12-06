//! Scroll-driven animations: an animation whose `animation-timeline` is `scroll()` or
//! `view()` follows how far a scroll container is scrolled, not the clock.
//!
//! Stylo creates such an animation paused, with a duration of 1 (see
//! `Animation::timeline`). Before each style pass the document works out where each
//! timeline is, from the last layout and the current scroll offsets, sets the animation's
//! progress to it, and restyles the element if it moved. Nothing redraws while nothing
//! scrolls.
//!
//! Supported: `scroll()` (`nearest`, `root`, `self`) and `view()` with its insets, on
//! either axis, over the default `cover` range. Not supported: named timelines
//! (`scroll-timeline-name`, `view-timeline-name`) and `animation-range`.

use style::invalidation::element::restyle_hints::RestyleHint;
use style::properties::ComputedValues;
use style::servo::animation::AnimationState;
use style::values::computed::CSSPixelLength;
use style::values::computed::{AnimationTimeline, Overflow};
use style::values::generics::animation::GenericViewTimelineInset;
use style::values::generics::length::GenericLengthPercentageOrAuto;
use style::values::specified::animation::{ScrollAxis, Scroller};

use crate::{BaseDocument, Node, NodeId};

/// The smallest change of progress worth a restyle.
const EPSILON: f64 = 1e-5;

/// Whether an axis is vertical, for an element with `style` (horizontal writing modes only:
/// the block axis is vertical).
fn is_vertical(axis: ScrollAxis) -> bool {
    matches!(axis, ScrollAxis::Block | ScrollAxis::Y)
}

impl BaseDocument {
    /// Sets the progress of every animation that follows a scroll or view progress
    /// timeline, and marks the elements whose progress moved for restyling. Returns
    /// whether any did.
    pub(crate) fn update_scroll_driven_animations(&mut self) -> bool {
        let animations = self.animations.clone();
        let mut sets = animations.sets.write();
        let mut any = false;
        for (key, set) in sets.iter_mut() {
            let Some(node_id) = self.nodes.id_of_opaque(key.node) else {
                continue;
            };
            let mut moved = false;
            for animation in set.animations.iter_mut() {
                if !animation.is_progress_based() || animation.state == AnimationState::Canceled {
                    continue;
                }
                let Some(progress) = self.timeline_progress(node_id, &animation.timeline) else {
                    continue;
                };
                let current = match animation.state {
                    AnimationState::Paused(progress) => progress,
                    _ => f64::NAN,
                };
                if !((current - progress).abs() < EPSILON) {
                    animation.state = AnimationState::Paused(progress);
                    moved = true;
                }
            }
            if moved {
                self.nodes[node_id].set_restyle_hint(RestyleHint::RESTYLE_SELF);
                any = true;
            }
        }
        any
    }

    /// How far along its timeline an animation on `node_id` is: 0 at the start, 1 at the end,
    /// beyond either outside it. `None` for a timeline that is inactive (no scroll container,
    /// nothing to scroll) or not supported.
    fn timeline_progress(&self, node_id: NodeId, timeline: &AnimationTimeline) -> Option<f64> {
        match timeline {
            AnimationTimeline::Auto | AnimationTimeline::Timeline(_) => None,
            AnimationTimeline::Scroll(scroll) => {
                let scroller = match scroll.scroller {
                    Scroller::Nearest => self.nearest_scroll_container(node_id)?,
                    Scroller::Root => self.root_element().id,
                    Scroller::SelfElement => node_id,
                };
                let node = &self.nodes[scroller];
                let vertical = is_vertical(scroll.axis);
                let (offset, range) = if vertical {
                    (
                        node.scroll_offset().y,
                        node.scroll_height() as f64 - node.client_height() as f64,
                    )
                } else {
                    (
                        node.scroll_offset().x,
                        node.scroll_width() as f64 - node.client_width() as f64,
                    )
                };
                (range > 0.0).then(|| offset / range)
            }
            AnimationTimeline::View(view) => {
                let scroller = self.nearest_scroll_container(node_id)?;
                let vertical = is_vertical(view.axis);
                let scroller_node = &self.nodes[scroller];
                let subject = &self.nodes[node_id];
                let port_size = if vertical {
                    scroller_node.client_height()
                } else {
                    scroller_node.client_width()
                } as f64;
                let (start_inset, end_inset) = insets(&view.inset, port_size);
                let subject_layout = subject.final_layout();
                let subject_size = if vertical {
                    subject_layout.size.height
                } else {
                    subject_layout.size.width
                } as f64;
                // Where the subject's border box is in the scrollport, as drawn.
                let subject_at = subject.absolute_position(0.0, 0.0);
                // `absolute_position` takes off a box's own scroll offset, which moves its
                // content, not the box: add it back for the scrollport.
                let own_scroll = scroller_node.scroll_offset();
                let port_at =
                    scroller_node.absolute_position(own_scroll.x as f32, own_scroll.y as f32);
                let border = scroller_node.final_layout().border;
                let offset = if vertical {
                    subject_at.y - port_at.y - border.top
                } else {
                    subject_at.x - port_at.x - border.left
                } as f64;
                // `cover`: from the subject's start edge meeting the scrollport's end edge to
                // its end edge leaving past the scrollport's start edge.
                let start = port_size - end_inset;
                let length = port_size - end_inset - start_inset + subject_size;
                (length > 0.0).then(|| (start - offset) / length)
            }
        }
    }

    /// The nearest ancestor of `node_id` that is a scroll container: one whose `overflow`
    /// is not `visible` (or `clip`) on either axis. The root element answers for the viewport.
    fn nearest_scroll_container(&self, node_id: NodeId) -> Option<NodeId> {
        let mut current = self.nodes[node_id].parent;
        while let Some(id) = current {
            let node: &Node = &self.nodes[id];
            if node.is_root_element() {
                return Some(id);
            }
            if node
                .primary_styles()
                .is_some_and(|style| is_scroll_container(&style))
            {
                return Some(id);
            }
            current = node.parent;
        }
        None
    }
}

fn is_scroll_container(style: &ComputedValues) -> bool {
    let scrolls = |overflow: Overflow| !matches!(overflow, Overflow::Visible | Overflow::Clip);
    let box_style = style.get_box();
    scrolls(box_style.overflow_x) || scrolls(box_style.overflow_y)
}

/// A `view()`'s start and end insets in CSS pixels. `auto` would be the scroll container's
/// `scroll-padding`; it is taken as 0.
fn insets(
    inset: &GenericViewTimelineInset<style::values::computed::LengthPercentage>,
    port_size: f64,
) -> (f64, f64) {
    let resolve = |value: &GenericLengthPercentageOrAuto<_>| match value {
        GenericLengthPercentageOrAuto::Auto => 0.0,
        GenericLengthPercentageOrAuto::LengthPercentage(length) => {
            let length: &style::values::computed::LengthPercentage = length;
            length.resolve(CSSPixelLength::new(port_size as f32)).px() as f64
        }
    };
    (resolve(&inset.start), resolve(&inset.end))
}
