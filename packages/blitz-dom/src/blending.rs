//! Which elements blend with what is behind them (`mix-blend-mode` other than
//! `normal`), so that `isolation: isolate` costs something only when it can
//! change a pixel.
//!
//! An isolated group is drawn offscreen and then composited, so that the
//! blending inside it sees only the group. Without a blending element inside
//! it, the group composites to exactly what drawing its content directly
//! would. A browser keeps such a group as cheap as a stacking context; a
//! renderer that always draws it offscreen pays for a second copy of every
//! pixel under it (on a Galaxy Tab A, an app root with `isolation: isolate`
//! took the GPU from 16 to 28ms a frame).

use crate::BaseDocument;
use crate::node::NodeFlags;
use blitz_traits::node_id::NodeId;

impl BaseDocument {
    /// Adds a node to, or removes it from, the list of blending elements. Called
    /// by the damage pass for every damaged node and for new pseudo-element
    /// boxes, the only ways for a node to start or stop blending.
    pub(crate) fn note_blending(&mut self, node_id: NodeId, blends: bool) {
        let node = &mut self.nodes[node_id];
        if node.flags.contains(NodeFlags::IS_BLENDING) == blends {
            return;
        }
        node.flags.set(NodeFlags::IS_BLENDING, blends);
        if blends {
            self.blending_nodes.push(node_id);
        } else {
            self.blending_nodes.retain(|&id| id != node_id);
        }
    }

    /// Whether an element with `isolation: isolate` has to be drawn as an
    /// isolated group: whether an element inside it (not itself) blends.
    pub fn isolation_needs_group(&self, node_id: NodeId) -> bool {
        self.blending_nodes.iter().any(|&id| {
            let Some(node) = self.nodes.get(id) else {
                return false;
            };
            // A freed id can belong to another node now, which lacks the flag.
            if !node.flags.contains(NodeFlags::IS_BLENDING) || !node.flags.is_in_document() {
                return false;
            }
            let mut parent = node.parent;
            while let Some(ancestor) = parent {
                if ancestor == node_id {
                    return true;
                }
                parent = self.nodes.get(ancestor).and_then(|node| node.parent);
            }
            false
        })
    }
}
