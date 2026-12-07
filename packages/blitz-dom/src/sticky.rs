//! `position: sticky`.
//!
//! A sticky box is laid out in flow (Taffy ignores its insets). Once layout and
//! the scroll positions are known it is shifted so that it stays inside the
//! inset rectangle of its nearest scrollport, without leaving its containing
//! block. The shift is stored in [`LayoutData::sticky_offset`] and applied by
//! painting, hit testing and CSSOM geometry through [`Node::visual_location`];
//! `final_layout().location` stays the in-flow position.
//!
//! The document keeps a list of its sticky boxes, maintained by the damage pass
//! ([`BaseDocument::note_sticky`], called for every restyled or inserted node)
//! and sorted by depth so that an outer sticky box is resolved before one nested
//! in it. The shifts are recomputed after every layout and on every scroll write
//! ([`BaseDocument::refresh_sticky_offsets`]): one walk up the containing-block
//! chain per sticky box, and nothing at all for documents without one.
//!
//! Not handled: a sticky table row or row group (they have no box of their own
//! in Blitz; a sticky cell works), a sticky non-atomic inline, and the
//! block-start/inline-start rule for overconstrained insets in vertical writing
//! modes (`top` and the inline-start side of `direction` win).
//!
//! [`LayoutData::sticky_offset`]: crate::node::LayoutData::sticky_offset
//! [`Node::visual_location`]: crate::node::Node::visual_location

use blitz_traits::node_id::NodeId;
use style::computed_values::direction::T as Direction;
use style::computed_values::position::T as Position;
use style::values::computed::LengthPercentage;
use style::values::computed::length::CSSPixelLength;
use style::values::generics::position::Inset as GenericInset;
use taffy::Point;

use crate::BaseDocument;
use crate::node::{Node, NodeFlags};

/// A registered sticky box. `depth` (DOM depth) keeps outer boxes before the
/// ones nested in them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StickyEntry {
    node: NodeId,
    depth: u32,
}

/// A rectangle given by its edges.
#[derive(Clone, Copy, Debug)]
struct Edges {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

fn resolve_inset<P>(inset: &GenericInset<P, LengthPercentage>, basis: f32) -> Option<f32> {
    match inset {
        GenericInset::LengthPercentage(value) => {
            Some(value.resolve(CSSPixelLength::new(basis)).px())
        }
        _ => None,
    }
}

impl BaseDocument {
    /// Adds a node to, or removes it from, the list of sticky boxes. Called by
    /// the damage pass for every damaged node and for new pseudo-element boxes,
    /// so the list follows style changes and insertions without a tree walk.
    pub(crate) fn note_sticky(&mut self, node_id: NodeId, is_sticky: bool) {
        // The flag mirrors membership of the list, so the usual case (nothing
        // changed) is one bit test.
        let node = &mut self.nodes[node_id];
        if node.flags.contains(NodeFlags::IS_STICKY) == is_sticky {
            return;
        }
        node.flags.set(NodeFlags::IS_STICKY, is_sticky);
        if is_sticky {
            // The depth is filled in, and the list sorted, after layout.
            self.sticky_nodes.push(StickyEntry {
                node: node_id,
                depth: 0,
            });
        } else {
            self.sticky_nodes.retain(|entry| entry.node != node_id);
            self.clear_sticky_offset(node_id);
        }
    }

    fn clear_sticky_offset(&mut self, node_id: NodeId) {
        if let Some(layout) = self
            .nodes
            .get_mut(node_id)
            .and_then(|node| node.try_layout_data_mut())
            && layout.sticky_offset != Point::ZERO
        {
            layout.sticky_offset = Point::ZERO;
            self.nodes.bump_geometry_generation();
            self.damage_node(node_id);
        }
    }

    /// Drops the entries of nodes that were removed or have left the document.
    /// A freed node id can be reused by an unrelated node, which does not carry
    /// the flag.
    fn prune_sticky_nodes(&mut self) {
        let mut entries = std::mem::take(&mut self.sticky_nodes);
        entries.retain(|entry| {
            let Some(node) = self.nodes.get_mut(entry.node) else {
                return false;
            };
            if !node.flags.contains(NodeFlags::IS_STICKY) {
                return false;
            }
            if !node.flags.is_in_document() {
                // Registered again by the damage pass if it is re-inserted.
                node.flags.remove(NodeFlags::IS_STICKY);
                self.clear_sticky_offset(entry.node);
                return false;
            }
            true
        });
        self.sticky_nodes = entries;
    }

    /// After layout: brings the list of sticky boxes up to date with the tree
    /// (removed nodes, moved subtrees) and resolves every shift.
    pub(crate) fn update_sticky_offsets(&mut self) {
        if self.sticky_nodes.is_empty() {
            return;
        }
        self.prune_sticky_nodes();
        let mut entries = std::mem::take(&mut self.sticky_nodes);
        for entry in entries.iter_mut() {
            entry.depth = 0;
            let mut parent = self.nodes[entry.node].parent;
            while let Some(id) = parent {
                entry.depth += 1;
                parent = self.nodes[id].parent;
            }
        }
        entries.sort_by_key(|entry| entry.depth);
        self.sticky_nodes = entries;
        self.resolve_sticky_offsets();
    }

    /// After a scroll position changed: moves every sticky box to where it
    /// sticks now, so that scripts and hit tests see the new position without
    /// waiting for the next layout.
    pub(crate) fn refresh_sticky_offsets(&mut self) {
        if self.sticky_nodes.is_empty() {
            return;
        }
        self.prune_sticky_nodes();
        self.resolve_sticky_offsets();
    }

    fn resolve_sticky_offsets(&mut self) {
        let mut changed = false;
        // Outer boxes first: a nested sticky box is measured from where its
        // sticky ancestors are drawn.
        for index in 0..self.sticky_nodes.len() {
            let node_id = self.sticky_nodes[index].node;
            let offset = self.sticky_offset_for(node_id).unwrap_or(Point::ZERO);
            if let Some(layout) = self.nodes[node_id].try_layout_data_mut()
                && layout.sticky_offset != offset
            {
                layout.sticky_offset = offset;
                changed = true;
                self.damage_node(node_id);
            }
        }
        if changed {
            // Memoised paint geometry (hoisted child positions) includes the shifts.
            self.nodes.bump_geometry_generation();
        }
    }

    /// The shift that keeps `node_id` inside the inset rectangle of its nearest
    /// scrollport and inside its containing block, for the current layout and
    /// scroll positions. `None` if the node generates no box.
    fn sticky_offset_for(&self, node_id: NodeId) -> Option<Point<f32>> {
        let node = self.nodes.get(node_id)?;
        let styles = node.primary_styles()?;
        if styles.get_box().position != Position::Sticky
            || node.display_style().is_none_or(|display| display.is_none())
        {
            return None;
        }
        node.try_layout_data()?;
        let inset_style = styles.get_position();
        if inset_style.top.is_auto()
            && inset_style.right.is_auto()
            && inset_style.bottom.is_auto()
            && inset_style.left.is_auto()
        {
            return None;
        }

        // Walk up the chain of boxes that position this one. `x`/`y` is the
        // in-flow position of the box in the coordinate space its current
        // ancestor lays its content out in (border-box origin, unscrolled).
        let layout = *node.final_layout();
        let mut x = layout.location.x;
        let mut y = layout.location.y;
        // The containing block, and the position of the box within it.
        let mut containing_block: Option<(&Node, f32, f32)> = None;
        // The nearest scroll container; `None` is the viewport.
        let mut scroller: Option<&Node> = None;
        // Inside a box fixed to the viewport, which page scrolling does not move.
        let mut viewport_fixed = false;

        let mut current = node.containing_block();
        while let Some(ancestor_id) = current {
            let ancestor = self.nodes.get(ancestor_id)?;
            if containing_block.is_none() && !ancestor.is_anonymous() {
                containing_block = Some((ancestor, x, y));
            }
            let visual = ancestor.visual_location();
            if ancestor.is_root_element() {
                x += visual.x;
                y += visual.y;
                break;
            }
            if ancestor.is_scroll_container() {
                scroller = Some(ancestor);
                break;
            }
            x += visual.x - ancestor.scroll_offset().x as f32;
            y += visual.y - ancestor.scroll_offset().y as f32;
            current = ancestor.containing_block();
            if ancestor.position() == Position::Fixed
                && current
                    .and_then(|id| self.nodes.get(id))
                    .is_some_and(Node::is_root_element)
            {
                viewport_fixed = true;
                break;
            }
        }
        let (cb_node, x_in_cb, y_in_cb) = containing_block?;

        // The scrollport: the scroll container's padding box, or the viewport,
        // in the space of `x`/`y`.
        let scrollport = match scroller {
            Some(scroller) => {
                let layout = scroller.final_layout();
                let scroll = scroller.scroll_offset();
                let x0 = layout.border.left + scroll.x as f32;
                let y0 = layout.border.top + scroll.y as f32;
                Edges {
                    x0,
                    y0,
                    x1: x0 + layout.size.width
                        - layout.border.left
                        - layout.border.right
                        - layout.scrollbar_size.width,
                    y1: y0 + layout.size.height
                        - layout.border.top
                        - layout.border.bottom
                        - layout.scrollbar_size.height,
                }
            }
            None => {
                let scale = self.viewport.scale();
                let width = self.viewport.window_size.0 as f32 / scale;
                let height = self.viewport.window_size.1 as f32 / scale;
                let scroll = if viewport_fixed {
                    crate::Point::ZERO
                } else {
                    self.viewport_scroll()
                };
                Edges {
                    x0: scroll.x as f32,
                    y0: scroll.y as f32,
                    x1: scroll.x as f32 + width,
                    y1: scroll.y as f32 + height,
                }
            }
        };

        // Percentage insets refer to the scroll container's content box.
        let (basis_width, basis_height) = match scroller {
            Some(scroller) => {
                let layout = scroller.final_layout();
                (
                    scrollport.x1 - scrollport.x0 - layout.padding.left - layout.padding.right,
                    scrollport.y1 - scrollport.y0 - layout.padding.top - layout.padding.bottom,
                )
            }
            None => (scrollport.x1 - scrollport.x0, scrollport.y1 - scrollport.y0),
        };

        // The containing block's content box. For a scroll container (and for
        // the root element, whose box may be shorter than the page) that is
        // the whole scrollable area, not the visible part.
        let cb_layout = cb_node.final_layout();
        let cb_x = x - x_in_cb;
        let cb_y = y - y_in_cb;
        let mut cb = Edges {
            x0: cb_x + cb_layout.border.left + cb_layout.padding.left,
            y0: cb_y + cb_layout.border.top + cb_layout.padding.top,
            x1: cb_x + cb_layout.size.width - cb_layout.border.right - cb_layout.padding.right,
            y1: cb_y + cb_layout.size.height - cb_layout.border.bottom - cb_layout.padding.bottom,
        };
        if scroller.is_some_and(|scroller| scroller.id == cb_node.id) || cb_node.is_root_element() {
            cb.x1 = cb.x1.max(
                cb_x + cb_layout.border.left + cb_node.scroll_width() - cb_layout.padding.right,
            );
            cb.y1 = cb.y1.max(
                cb_y + cb_layout.border.top + cb_node.scroll_height() - cb_layout.padding.bottom,
            );
        }

        // When both insets of an axis cannot be honoured, the block-start and
        // inline-start ones win.
        let left_wins = cb_node
            .primary_styles()
            .is_none_or(|styles| styles.get_inherited_box().direction == Direction::Ltr);

        Some(Point {
            x: axis_offset(
                Axis {
                    position: x,
                    size: layout.size.width,
                    margin_start: layout.margin.left,
                    margin_end: layout.margin.right,
                    start_inset: resolve_inset(&inset_style.left, basis_width),
                    end_inset: resolve_inset(&inset_style.right, basis_width),
                    start_wins: left_wins,
                },
                (scrollport.x0, scrollport.x1),
                (cb.x0, cb.x1),
            ),
            y: axis_offset(
                Axis {
                    position: y,
                    size: layout.size.height,
                    margin_start: layout.margin.top,
                    margin_end: layout.margin.bottom,
                    start_inset: resolve_inset(&inset_style.top, basis_height),
                    end_inset: resolve_inset(&inset_style.bottom, basis_height),
                    start_wins: true,
                },
                (scrollport.y0, scrollport.y1),
                (cb.y0, cb.y1),
            ),
        })
    }
}

/// One axis of a sticky box.
#[derive(Clone, Copy, Debug)]
struct Axis {
    /// In-flow start of the border box.
    position: f32,
    /// Border-box size.
    size: f32,
    margin_start: f32,
    margin_end: f32,
    /// The insets (`None` is `auto`).
    start_inset: Option<f32>,
    end_inset: Option<f32>,
    /// Which inset wins when the box does not fit between the two.
    start_wins: bool,
}

/// Moves the box inside the inset edges of the scrollport, then keeps its
/// margin box inside its containing block. Returns the shift to apply.
///
/// CSS Positioned Layout 3, section 3.4: when the box is larger than the space
/// between the two insets, the losing inset is reduced by the difference.
fn axis_offset(axis: Axis, scrollport: (f32, f32), containing_block: (f32, f32)) -> f32 {
    let mut start_inset = axis.start_inset.unwrap_or(0.0);
    let mut end_inset = axis.end_inset.unwrap_or(0.0);
    let available = scrollport.1 - scrollport.0 - start_inset - end_inset;
    let deficit = (axis.size - available).max(0.0);
    if axis.start_wins {
        end_inset -= deficit;
    } else {
        start_inset -= deficit;
    }

    let mut position = axis.position;
    if axis.end_inset.is_some() {
        position = position.min(scrollport.1 - end_inset - axis.size);
    }
    if axis.start_inset.is_some() {
        position = position.max(scrollport.0 + start_inset);
    }
    if !axis.start_wins && axis.end_inset.is_some() {
        position = position.min(scrollport.1 - end_inset - axis.size);
    }

    // The box never leaves its containing block, and a box that already
    // overflows it is not moved any further out.
    let min = containing_block.0 + axis.margin_start;
    let max = containing_block.1 - axis.margin_end - axis.size;
    if position > axis.position {
        position = position.min(max.max(axis.position));
    } else if position < axis.position {
        position = position.max(min.min(axis.position));
    }
    position - axis.position
}
