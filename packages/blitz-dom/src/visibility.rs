//! Visibility observation: the `visible` event.
//!
//! A node observed with [`BaseDocument::observe_visibility`] is told how much of it is in
//! view, once when that is first known and then each time it comes into or goes out of
//! view. This is what an `IntersectionObserver` with the default options reports (the root
//! is the viewport, with no margin, and the one threshold is 0), for documents with no
//! script to make one.
//!
//! The observed nodes are checked at the end of every [`resolve`](BaseDocument::resolve),
//! which follows every layout and every scroll. Each check walks up the node's
//! containing-block chain, and there is nothing to do for a document that observes
//! nothing.
//!
//! Not handled: `clip-path`, `contain: paint` and the clip of a replaced element or a
//! sub-document's frame. Only an ancestor's `overflow` and the viewport clip.

use blitz_traits::events::{BlitzRect, BlitzVisibleEvent, DomEventData};
use blitz_traits::node_id::NodeId;
use style::computed_values::overflow_x::T as Overflow;
use style::values::specified::box_::DisplayInside;
use web_time::{SystemTime, UNIX_EPOCH};

use crate::BaseDocument;
use crate::document::{BoundingRect, VisibilityObserverEntry};

impl BaseDocument {
    /// Observe `node_id` coming into and going out of view. It gets a `visible` event after
    /// the next layout that finds it in the document, whether or not it is in view, and
    /// another each time [`is_intersecting`](BlitzVisibleEvent::is_intersecting) changes.
    ///
    /// Observations are reference-counted per node: each call should be paired with a call
    /// to [`unobserve_visibility`](Self::unobserve_visibility). A node that is dropped is no
    /// longer observed. One that is only taken out of the document stays observed, gets no
    /// event while it is out, and is told afresh once it is back in.
    pub fn observe_visibility(&mut self, node_id: NodeId) {
        let order = self.next_visibility_observer_order;
        self.visibility_observers
            .entry(node_id)
            .and_modify(|entry| entry.count = entry.count.saturating_add(1))
            .or_insert_with(|| {
                self.next_visibility_observer_order += 1;
                VisibilityObserverEntry {
                    count: 1,
                    order,
                    was_intersecting: None,
                }
            });
    }

    /// Stop observing `node_id`, once this has been called as many times as
    /// [`observe_visibility`](Self::observe_visibility) was.
    pub fn unobserve_visibility(&mut self, node_id: NodeId) {
        if let std::collections::hash_map::Entry::Occupied(mut entry) =
            self.visibility_observers.entry(node_id)
        {
            if entry.get().count <= 1 {
                entry.remove();
            } else {
                entry.get_mut().count -= 1;
            }
        }
    }

    /// Queue a `visible` event for each observed node that has not had one yet or whose
    /// [`is_intersecting`](BlitzVisibleEvent::is_intersecting) has changed since its last.
    /// Layout, scroll offsets and transforms must be up to date.
    pub(crate) fn check_visibility_observers(&mut self) {
        if self.visibility_observers.is_empty() {
            return;
        }

        let (width, height) = self.viewport.logical_size();
        let root_bounds = BoundingRect {
            x: 0.0,
            y: 0.0,
            width: width as f64,
            height: height as f64,
        };

        let mut observers = std::mem::take(&mut self.visibility_observers);
        let mut changed = Vec::new();
        for (&node_id, entry) in observers.iter_mut() {
            let in_document = self
                .get_node(node_id)
                .is_some_and(|node| node.flags.is_in_document());
            if !in_document {
                entry.was_intersecting = None;
                continue;
            }

            let (target, intersection) = self.viewport_intersection(node_id, root_bounds);
            let is_intersecting = intersection.is_some();
            if entry.was_intersecting != Some(is_intersecting) {
                entry.was_intersecting = Some(is_intersecting);
                changed.push((entry.order, node_id, target, intersection));
            }
        }
        self.visibility_observers = observers;
        if changed.is_empty() {
            return;
        }

        // Nodes are told in the order they were observed in
        changed.sort_unstable_by_key(|(order, ..)| *order);
        let time_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_millis() as u64);
        for (_, node_id, target, intersection) in changed {
            let target_area = target.width * target.height;
            let intersection_ratio = match intersection {
                Some(rect) if target_area > 0.0 => rect.width * rect.height / target_area,
                // A box with no area is all in view if it is in view at all
                Some(_) => 1.0,
                None => 0.0,
            };
            let event = BlitzVisibleEvent {
                bounding_client_rect: target.into(),
                intersection_rect: intersection.unwrap_or(BoundingRect::ZERO).into(),
                intersection_ratio,
                is_intersecting: intersection.is_some(),
                root_bounds: root_bounds.into(),
                time_ms,
            };
            self.queue_ua_event(node_id, DomEventData::Visible(event));
        }
    }

    /// The border box of `node_id` and the part of it that is in view: what is left once it
    /// has been clipped by each box on its containing-block chain that clips its overflow,
    /// and then by `root_bounds`. All in viewport coordinates.
    ///
    /// The part in view is `None` when the node is not intersecting. Following
    /// `IntersectionObserver`, a rect that only touches the edge of what clips it is still
    /// intersecting, with an empty rect. That is what makes a box with no area intersect at
    /// all. A node without a box (`display: none`, say) has an empty border box at the
    /// origin and is not intersecting.
    fn viewport_intersection(
        &self,
        node_id: NodeId,
        root_bounds: BoundingRect,
    ) -> (BoundingRect, Option<BoundingRect>) {
        let node = &self.nodes[node_id];
        // Stylo drops the styles of a `display: none` subtree
        let has_box = node.primary_styles().is_some_and(|styles| {
            !matches!(
                styles.get_box().display.inside(),
                DisplayInside::None | DisplayInside::Contents
            )
        });
        let target = match has_box {
            true => self.get_client_bounding_rect(node_id),
            false => None,
        };
        let Some(target) = target else {
            return (BoundingRect::ZERO, None);
        };

        let mut rect = target;
        let mut current = node.containing_block().or(node.parent);
        while let Some(ancestor) = current.and_then(|id| self.get_node(id)) {
            current = ancestor.containing_block();
            // The root element's `overflow` is the viewport's, which clips last. An
            // anonymous block is not the box its style came from.
            if ancestor.is_root_element() || ancestor.is_anonymous() {
                continue;
            }
            let (clips_x, clips_y) = match ancestor.primary_styles() {
                Some(styles) => (
                    styles.get_box().overflow_x != Overflow::Visible,
                    styles.get_box().overflow_y != Overflow::Visible,
                ),
                None => (false, false),
            };
            if !clips_x && !clips_y {
                continue;
            }
            let Some(clip) = self.client_box_rect(ancestor.id, true) else {
                continue;
            };
            match clip_inclusive(rect, clip, clips_x, clips_y) {
                Some(clipped) => rect = clipped,
                None => return (target, None),
            }
        }

        (target, clip_inclusive(rect, root_bounds, true, true))
    }
}

/// `rect` clipped to `clip` in the axes asked for, or `None` if that leaves nothing. A rect
/// that only touches `clip`'s edge is left with an empty rect on that edge.
fn clip_inclusive(
    rect: BoundingRect,
    clip: BoundingRect,
    clips_x: bool,
    clips_y: bool,
) -> Option<BoundingRect> {
    let (mut x0, mut x1) = (rect.x, rect.x + rect.width);
    let (mut y0, mut y1) = (rect.y, rect.y + rect.height);
    if clips_x {
        x0 = x0.max(clip.x);
        x1 = x1.min(clip.x + clip.width);
    }
    if clips_y {
        y0 = y0.max(clip.y);
        y1 = y1.min(clip.y + clip.height);
    }
    (x0 <= x1 && y0 <= y1).then_some(BoundingRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

impl From<BoundingRect> for BlitzRect {
    fn from(rect: BoundingRect) -> Self {
        BlitzRect {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }
}
