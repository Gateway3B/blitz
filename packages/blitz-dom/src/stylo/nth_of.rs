//! Sibling invalidation for `:nth-child(An+B of S)` and
//! `:nth-last-child(An+B of S)` (Selectors 4 §14.3).
//!
//! When an element starts or stops matching `S`, its siblings move up or down
//! among the elements matching `S`, so their index changes although nothing
//! about them did. Stylo's snapshot invalidation only follows selectors from
//! the changed element to its descendants and later siblings, so as in Gecko
//! (`RestyleManager::RestyleSiblingsForNthOf`) the siblings are restyled here.

use std::mem;

use blitz_traits::node_id::NodeId;
use markup5ever::{QualName, local_name, ns};
use selectors::matching::ElementSelectorFlags;
use style::Atom;
use style::invalidation::element::restyle_hints::RestyleHint;
use style::values::GenericAtomIdent;
use style_dom::ElementState;

use crate::node::parse_classes;

impl crate::document::BaseDocument {
    /// Restyle the siblings of `node_id` if changing its attribute `name` can
    /// change whether it matches the `S` of an `:nth-child(An+B of S)`. Call
    /// before the change, with the value it is changing to (`None` if removed).
    pub(crate) fn restyle_siblings_for_nth_of_attribute(
        &mut self,
        node_id: NodeId,
        name: &QualName,
        new_value: Option<&str>,
    ) {
        if !self.parent_has_nth_of_selector(node_id) {
            return;
        }
        let Some(element) = self.nodes[node_id].element_data() else {
            return;
        };
        let attr = GenericAtomIdent(name.local.clone());
        let is_class = name.ns == ns!() && name.local == local_name!("class");
        let is_id = name.ns == ns!() && name.local == local_name!("id");
        let new_classes = match new_value {
            Some(value) if is_class => parse_classes(value),
            _ => Default::default(),
        };
        let new_id = new_value.filter(|_| is_id).map(Atom::from);
        let affects_nth_of = self.stylist.iter_origins().any(|(data, _)| {
            if data.might_have_nth_of_attribute_dependency(&attr) {
                return true;
            }
            // Only the classes and id that are added or removed can change
            // what the element matches.
            if is_class {
                let old_classes = &element.classes;
                let removed = old_classes.iter().filter(|c| !new_classes.contains(c));
                let added = new_classes.iter().filter(|c| !old_classes.contains(c));
                removed
                    .chain(added)
                    .any(|class| data.might_have_nth_of_class_dependency(class))
            } else if is_id && element.id != new_id {
                element
                    .id
                    .iter()
                    .chain(&new_id)
                    .any(|id| data.might_have_nth_of_id_dependency(id))
            } else {
                false
            }
        });
        if affects_nth_of {
            self.restyle_siblings_for_nth_of(node_id);
        }
    }

    /// Restyle the siblings of `node_id` if a change to the `state` bits of its
    /// element state can change whether it matches the `S` of an
    /// `:nth-child(An+B of S)`.
    pub(crate) fn restyle_siblings_for_nth_of_state(
        &mut self,
        node_id: NodeId,
        state: ElementState,
    ) {
        if self.parent_has_nth_of_selector(node_id)
            && self
                .stylist
                .iter_origins()
                .any(|(data, _)| data.has_nth_of_state_dependency(state))
        {
            self.restyle_siblings_for_nth_of(node_id);
        }
    }

    /// Whether a child of `node_id`'s parent was matched against an
    /// `:nth-child(An+B of S)`. Selector matching records that on the parent.
    fn parent_has_nth_of_selector(&self, node_id: NodeId) -> bool {
        self.nodes[node_id].parent.is_some_and(|parent_id| {
            self.nodes[parent_id]
                .selector_flags()
                .get()
                .contains(ElementSelectorFlags::HAS_SLOW_SELECTOR_NTH_OF)
        })
    }

    /// Restyle the siblings whose index among the elements matching `S` moves
    /// when `node_id` starts or stops matching it: the later ones for
    /// `:nth-child()`, the earlier ones for `:nth-last-child()`. The parent's
    /// selector flags say which of the two its children were matched against.
    fn restyle_siblings_for_nth_of(&mut self, node_id: NodeId) {
        let Some(parent_id) = self.nodes[node_id].parent else {
            return;
        };
        let flags = self.nodes[parent_id].selector_flags().get();
        let children = mem::take(&mut self.nodes[parent_id].children);
        if let Some(index) = children.iter().position(|id| *id == node_id) {
            let earlier = if flags.contains(ElementSelectorFlags::HAS_SLOW_SELECTOR) {
                &children[..index]
            } else {
                &[]
            };
            let later = if flags.contains(ElementSelectorFlags::HAS_SLOW_SELECTOR_LATER_SIBLINGS) {
                &children[index + 1..]
            } else {
                &[]
            };
            for id in earlier.iter().chain(later) {
                self.nodes[*id].set_restyle_hint(RestyleHint::restyle_subtree());
            }
        }
        self.nodes[parent_id].children = children;
    }
}
