//! Versioned storage for the nodes of the DOM tree.

use std::ops::{Index, IndexMut};
use std::sync::atomic::{AtomicU64, Ordering};

use blitz_traits::node_id::NodeId;
use slotmap::{Key as _, KeyData, SlotMap};
use style::stylesheets::UrlExtraData;

use crate::Node;
use style::dom::OpaqueNode;

/// The [`OpaqueNode`] (Stylo's `usize` node identity) of a node id.
///
/// On a 64-bit target that is the whole id. A 32-bit `usize` cannot hold a
/// 32-bit slot index and a 32-bit version, and keeping only the index made
/// every node of a reused slot share one identity and never resolve back to
/// its id: on a 32-bit Android tablet an element rebuilt after a page change
/// stopped restyling when its attributes changed. There it packs the low 24
/// bits of the index and the low 8 of the version; see [`opaque_parts`].
#[inline(always)]
pub(crate) fn opaque_of(id: NodeId) -> OpaqueNode {
    #[cfg(target_pointer_width = "64")]
    {
        OpaqueNode(id.as_u64() as usize)
    }
    #[cfg(not(target_pointer_width = "64"))]
    {
        OpaqueNode(pack_opaque(id.as_u64()) as usize)
    }
}

/// A node id's slot index and version, packed into 32 bits: the low 24 bits
/// of the index, then the low 8 of the version.
#[cfg_attr(target_pointer_width = "64", allow(dead_code))]
pub(crate) fn pack_opaque(raw: u64) -> u32 {
    let index = raw as u32;
    let version = (raw >> 32) as u32;
    (index & 0x00FF_FFFF) | (version << 24)
}

/// The slot index and the low 8 bits of the version in a packed identity.
#[cfg_attr(target_pointer_width = "64", allow(dead_code))]
pub(crate) fn opaque_parts(packed: u32) -> (u32, u32) {
    (packed & 0x00FF_FFFF, packed >> 24)
}

slotmap::new_key_type! {
    /// The internal [`slotmap`] key for node storage. Only used at the
    /// storage boundary: all public APIs use [`NodeId`].
    struct NodeKey;
}

#[inline(always)]
fn to_key(id: NodeId) -> NodeKey {
    NodeKey::from(KeyData::from_ffi(id.as_u64()))
}

#[inline(always)]
fn to_id(key: NodeKey) -> NodeId {
    NodeId::from_u64(key.data().as_ffi())
}

/// The versioned map in which the nodes of the DOM tree are stored, backed by
/// a [`slotmap::SlotMap`].
///
/// Nodes are addressed by [`NodeId`], which carries the slot's version in
/// addition to its index: when a node is dropped and its slot reused, ids
/// referring to the dropped node no longer resolve ([`NodeTree::get`] returns
/// `None`, and indexing panics) instead of aliasing the new occupant.
pub struct NodeTree {
    map: SlotMap<NodeKey, Node>,
    /// The version of the live node in each slot (0 for none), to resolve a
    /// packed [`OpaqueNode`] back to its id on targets where it cannot hold one.
    #[cfg(not(target_pointer_width = "64"))]
    versions: Vec<u32>,
    /// Bumped whenever box geometry may have moved (layout ran or a scroll
    /// offset changed). Values derived from `final_layout()` (e.g. hoisted
    /// paint child offsets) are memoised against it. Starts at 1 so that a
    /// stamp of 0 is never current.
    geometry_generation: AtomicU64,
    /// Scroll offset of the viewport (the root element scrolls the viewport,
    /// so its offset lives here rather than on the node).
    viewport_scroll: crate::Point<f64>,
    /// Whether inline `<svg>` subtrees of this document are rendered natively
    /// (see `DocumentConfig::native_svg`). Read during styling, which only has
    /// the node tree at hand.
    native_svg: bool,
    /// The document URL, for resolving `url()`s in SVG presentation
    /// attributes, which are styled with only the node tree at hand.
    url_data: UrlExtraData,
}

impl NodeTree {
    pub(crate) fn new(native_svg: bool, url_data: UrlExtraData) -> Self {
        Self {
            map: SlotMap::with_key(),
            #[cfg(not(target_pointer_width = "64"))]
            versions: Vec::new(),
            geometry_generation: AtomicU64::new(1),
            viewport_scroll: crate::Point::ZERO,
            native_svg,
            url_data,
        }
    }

    #[cfg_attr(not(feature = "svg-native"), allow(dead_code))]
    pub(crate) fn url_data(&self) -> &UrlExtraData {
        &self.url_data
    }

    pub(crate) fn set_url_data(&mut self, url_data: UrlExtraData) {
        self.url_data = url_data;
    }

    /// Whether inline `<svg>` subtrees are rendered natively from the live DOM.
    pub fn native_svg(&self) -> bool {
        self.native_svg
    }

    pub fn viewport_scroll(&self) -> crate::Point<f64> {
        self.viewport_scroll
    }

    /// Memoised paint geometry may depend on the viewport scroll, so this
    /// bumps the geometry generation like any other scroll write.
    pub(crate) fn set_viewport_scroll(&mut self, scroll: crate::Point<f64>) {
        self.viewport_scroll = scroll;
        self.bump_geometry_generation();
    }

    /// See the `geometry_generation` field.
    pub fn geometry_generation(&self) -> u64 {
        self.geometry_generation.load(Ordering::Relaxed)
    }

    pub(crate) fn bump_geometry_generation(&self) {
        self.geometry_generation.fetch_add(1, Ordering::Relaxed);
    }

    /// The number of live nodes in the map.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Whether `id` resolves to a live node.
    pub fn contains_key(&self, id: NodeId) -> bool {
        self.map.contains_key(to_key(id))
    }

    /// Get a reference to the node with the given id, if it is still live.
    pub fn get(&self, id: NodeId) -> Option<&Node> {
        self.map.get(to_key(id))
    }

    /// Get a mutable reference to the node with the given id, if it is still live.
    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.map.get_mut(to_key(id))
    }

    /// Insert a node constructed with knowledge of its own id.
    pub(crate) fn insert_with_key(&mut self, f: impl FnOnce(NodeId) -> Node) -> NodeId {
        let id = to_id(self.map.insert_with_key(|key| f(to_id(key))));
        #[cfg(not(target_pointer_width = "64"))]
        {
            let index = id.as_u64() as u32 as usize;
            if self.versions.len() <= index {
                self.versions.resize(index + 1, 0);
            }
            self.versions[index] = (id.as_u64() >> 32) as u32;
        }
        id
    }

    /// Remove the node with the given id, returning it if it was still live.
    pub(crate) fn remove(&mut self, id: NodeId) -> Option<Node> {
        let node = self.map.remove(to_key(id));
        #[cfg(not(target_pointer_width = "64"))]
        if node.is_some()
            && let Some(version) = self.versions.get_mut(id.as_u64() as u32 as usize)
        {
            *version = 0;
        }
        node
    }

    /// The id of the live node with this [`OpaqueNode`], if there is one.
    pub fn id_of_opaque(&self, opaque: OpaqueNode) -> Option<NodeId> {
        #[cfg(target_pointer_width = "64")]
        let id = NodeId::from_u64(opaque.id() as u64);
        #[cfg(not(target_pointer_width = "64"))]
        let id = {
            let (index, version_bits) = opaque_parts(opaque.id() as u32);
            let version = *self.versions.get(index as usize)?;
            if version == 0 || version & 0xFF != version_bits {
                return None;
            }
            NodeId::from_u64(((version as u64) << 32) | index as u64)
        };
        self.contains_key(id).then_some(id)
    }

    /// Iterate over all live `(NodeId, &Node)` pairs.
    pub fn iter(&self) -> impl Iterator<Item = (NodeId, &Node)> {
        self.map.iter().map(|(key, node)| (to_id(key), node))
    }

    /// Iterate over all live `(NodeId, &mut Node)` pairs.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (NodeId, &mut Node)> {
        self.map.iter_mut().map(|(key, node)| (to_id(key), node))
    }
}

impl Index<NodeId> for NodeTree {
    type Output = Node;

    #[track_caller]
    #[inline]
    fn index(&self, id: NodeId) -> &Node {
        &self.map[to_key(id)]
    }
}

impl IndexMut<NodeId> for NodeTree {
    #[track_caller]
    #[inline]
    fn index_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.map[to_key(id)]
    }
}

#[cfg(test)]
mod tests {
    use super::{opaque_parts, pack_opaque};

    fn raw(index: u32, version: u32) -> u64 {
        ((version as u64) << 32) | index as u64
    }

    #[test]
    fn a_packed_identity_keeps_the_index_and_the_low_version_bits() {
        assert_eq!(opaque_parts(pack_opaque(raw(3763, 3))), (3763, 3));
        assert_eq!(opaque_parts(pack_opaque(raw(0, 1))), (0, 1));
        assert_eq!(
            opaque_parts(pack_opaque(raw(0x00FF_FFFF, 255))),
            (0x00FF_FFFF, 255)
        );
        assert_eq!(opaque_parts(pack_opaque(raw(7, 257))), (7, 1));
    }

    #[test]
    fn two_versions_of_a_slot_have_different_identities() {
        // A node, and the node that took its slot after it was dropped.
        assert_ne!(pack_opaque(raw(3763, 1)), pack_opaque(raw(3763, 3)));
    }
}
