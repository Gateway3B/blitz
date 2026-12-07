//! Container size queries (`@container`, `container-type`, `cqw`/`cqh`/... units).
//!
//! Stylo evaluates the queries; it asks the DOM for a container's size through
//! `TElement::query_container_size`. That size comes from layout, and layout
//! needs styles, so the two are resolved in turns:
//!
//! 1. Style. Containers that have never been laid out report no size, so
//!    their queries are unknown and container units fall back to the small
//!    viewport, as the spec says for an element with no eligible container.
//! 2. Layout.
//! 3. Compare each size container's content box with the size its
//!    descendants were last styled against. Where it differs, record the new
//!    size and restyle the container's descendants, then go back to 1.
//!
//! A container's own style never depends on its own size, and size containment
//! means its size doesn't depend on its descendants' styles, so each level of
//! container nesting settles in one extra turn. [`MAX_CONTAINER_QUERY_PASSES`]
//! bounds the turns for content that breaks that assumption (Blitz doesn't
//! apply size containment to the container's intrinsic size yet).

use std::sync::atomic::{AtomicU32, Ordering};

use blitz_traits::node_id::NodeId;
use style::invalidation::element::restyle_hints::RestyleHint;
use style::values::specified::box_::ContainerType;

use crate::BaseDocument;
use crate::node::Node;

/// How many times `resolve` restyles for container size changes in one call.
pub(crate) const MAX_CONTAINER_QUERY_PASSES: usize = 8;

/// The content-box size (in CSS pixels) that an element's descendants were
/// last styled against, or unknown if it has not been laid out as a size
/// container.
///
/// Read by the (possibly parallel) style traversal and written between
/// traversals, hence the atomics.
#[derive(Debug)]
pub struct ContainerQuerySize {
    width: AtomicU32,
    height: AtomicU32,
}

const UNKNOWN: u32 = f32::NAN.to_bits();

impl Default for ContainerQuerySize {
    fn default() -> Self {
        Self {
            width: AtomicU32::new(UNKNOWN),
            height: AtomicU32::new(UNKNOWN),
        }
    }
}

impl ContainerQuerySize {
    pub fn get(&self) -> Option<(f32, f32)> {
        let width = f32::from_bits(self.width.load(Ordering::Relaxed));
        let height = f32::from_bits(self.height.load(Ordering::Relaxed));
        (!width.is_nan() && !height.is_nan()).then_some((width, height))
    }

    fn set(&self, size: Option<(f32, f32)>) {
        let (width, height) = size.unwrap_or((f32::NAN, f32::NAN));
        self.width.store(width.to_bits(), Ordering::Relaxed);
        self.height.store(height.to_bits(), Ordering::Relaxed);
    }
}

/// The content-box size `node` offers to container size queries right now:
/// `None` unless it is a size container that generates a box.
fn current_container_size(node: &Node) -> Option<(f32, f32)> {
    let style = node.primary_styles()?;
    let box_style = style.get_box();
    let container_type: ContainerType = box_style.container_type;
    if !container_type.is_size_container_type() {
        return None;
    }
    let display = box_style.display;
    if display.is_none() || display.is_contents() {
        return None;
    }
    let layout = node.final_layout();
    let width = layout.size.width
        - layout.padding.left
        - layout.padding.right
        - layout.border.left
        - layout.border.right
        - layout.scrollbar_size.width;
    let height = layout.size.height
        - layout.padding.top
        - layout.padding.bottom
        - layout.border.top
        - layout.border.bottom
        - layout.scrollbar_size.height;
    Some((width.max(0.0), height.max(0.0)))
}

impl BaseDocument {
    /// Return every element below `node_id` to the unstyled state, so the next
    /// style traversal computes its style as for a new element.
    fn discard_descendant_styles(&mut self, node_id: NodeId) {
        let mut stack: Vec<NodeId> = self.nodes[node_id].children.to_vec();
        let mut any = false;
        while let Some(id) = stack.pop() {
            let node = &self.nodes[id];
            if !node.is_element() {
                continue;
            }
            // SAFETY: no style traversal is running and no borrows of the
            // element data are held across this call.
            unsafe { node.stylo_element_data().clear() };
            node.set_dirty_descendants();
            stack.extend(node.children.iter().copied());
            any = true;
        }
        if any {
            let node = &self.nodes[node_id];
            node.set_dirty_descendants();
            node.mark_ancestors_dirty();
        }
    }

    /// Whether any size container's content box differs from the size its
    /// descendants were styled against. Call after layout.
    pub(crate) fn container_query_sizes_changed(&self) -> bool {
        self.size_container_nodes.iter().any(|&node_id| {
            self.nodes.get(node_id).is_some_and(|node| {
                node.element_data().is_some_and(|data| {
                    data.container_query_size.get() != current_container_size(node)
                })
            })
        })
    }

    /// Record every size container's laid-out size and restyle the descendants
    /// of those whose size changed. Elements that stopped being size containers
    /// (or left the document) are forgotten.
    ///
    /// Must run after `clear_damage_and_dirty_flags`, so that the restyle hints
    /// survive into the next style traversal.
    pub(crate) fn restyle_for_container_query_sizes(&mut self) {
        let candidates: Vec<NodeId> = self.size_container_nodes.iter().copied().collect();
        for node_id in candidates {
            let Some(node) = self.nodes.get(node_id) else {
                self.size_container_nodes.remove(&node_id);
                continue;
            };
            let Some(data) = node.element_data() else {
                self.size_container_nodes.remove(&node_id);
                continue;
            };
            let new_size = current_container_size(node);
            let old_size = data.container_query_size.get();
            let still_a_container = node.flags.is_in_document()
                && node
                    .primary_styles()
                    .is_some_and(|style| style.get_box().container_type.is_size_container_type());
            if !still_a_container {
                self.size_container_nodes.remove(&node_id);
            }
            if new_size == old_size {
                continue;
            }
            data.container_query_size.set(new_size);

            // The container's own style doesn't depend on its size; everything
            // below it may (rules inside `@container`, container units).
            if old_size.is_none() {
                // First measurement. The descendants were styled without a
                // container size and that result was never painted, so it must
                // not act as the before-change style for transitions: a query
                // that matches from the start would otherwise animate in from
                // the unmatched style. Style them again from scratch.
                self.discard_descendant_styles(node_id);
            } else {
                let children = node.children.clone();
                for child_id in children {
                    let child = &mut self.nodes[child_id];
                    if child.is_element() {
                        child.set_restyle_hint(RestyleHint::restyle_subtree());
                    }
                }
            }
            // The container's `::before`/`::after` query the container itself.
            let node = &mut self.nodes[node_id];
            let has_pseudos = node
                .element_data()
                .is_some_and(|data| data.before.is_some() || data.after.is_some());
            if has_pseudos {
                node.set_restyle_hint(RestyleHint::RESTYLE_PSEUDOS);
            }
        }
    }
}
