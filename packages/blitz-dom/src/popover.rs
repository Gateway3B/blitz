//! The HTML `popover` attribute (<https://html.spec.whatwg.org/#the-popover-attribute>):
//! which popovers are showing, and so in the top layer.
//!
//! A showing popover has [`ElementState::POPOVER_OPEN`] (`:popover-open`) and is listed in
//! [`BaseDocument::top_layer`] in the order it was shown, which is the order the top layer is
//! painted in. Layout and the paint tree read the state bit (see [`Node::is_top_layer_box`]):
//! the box is laid out against the viewport whatever its ancestors are
//! (`LayoutPassState::layout_top_layer`) and painted after everything else in the document
//! (`layout::paint_tree`).
//!
//! There is no script here, so the methods of the `HTMLElement` interface are methods of the
//! document: [`show_popover`](BaseDocument::show_popover),
//! [`hide_popover`](BaseDocument::hide_popover), [`toggle_popover`](BaseDocument::toggle_popover).
//! `popovertarget` buttons, the Escape key and a press outside an `auto` popover call them too.
//!
//! Not implemented: `beforetoggle` and `toggle` events, `::backdrop`, focus changes on showing
//! and hiding, and `popover=hint` as a state of its own (it behaves as `auto`).

use blitz_traits::node_id::NodeId;
use markup5ever::local_name;
use style_dom::ElementState;

use crate::BaseDocument;
use crate::layout::damage::ALL_DAMAGE;
use crate::node::Node;

/// The states of the `popover` attribute that make an element a popover.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PopoverKind {
    /// `auto`, the empty string and (for now) `hint`: closes other `auto` popovers when shown,
    /// and is closed by Escape or a press outside it.
    Auto,
    /// `manual`, and any other value (the attribute's invalid value default): only opened and
    /// closed explicitly.
    Manual,
}

impl PopoverKind {
    fn from_attr(value: &str) -> Self {
        if value.is_empty()
            || value.eq_ignore_ascii_case("auto")
            || value.eq_ignore_ascii_case("hint")
        {
            Self::Auto
        } else {
            Self::Manual
        }
    }
}

/// What a `popovertarget` button does to its popover (`popovertargetaction`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum PopoverTargetAction {
    Toggle,
    Show,
    Hide,
}

impl Node {
    /// Whether this element is a popover that is showing (`:popover-open`).
    pub fn is_popover_open(&self) -> bool {
        self.element_data()
            .is_some_and(|el| el.element_state.contains(ElementState::POPOVER_OPEN))
    }

    /// Whether this box is in the top layer and positioned there: a showing popover whose
    /// `position` is `fixed` or `absolute` (which the UA stylesheet gives every popover).
    ///
    /// Such a box is laid out against the viewport rather than an ancestor, is the root of a
    /// stacking context, and is painted and hit-tested above the rest of the document.
    pub fn is_top_layer_box(&self) -> bool {
        self.is_popover_open() && self.is_out_of_flow()
    }
}

impl BaseDocument {
    /// The showing popovers, in the order they were shown: the top layer, bottom to top.
    pub fn top_layer(&self) -> &[NodeId] {
        &self.top_layer
    }

    /// Whether `node_id` is a popover that is showing.
    pub fn is_popover_open(&self, node_id: NodeId) -> bool {
        self.nodes
            .get(node_id)
            .is_some_and(|node| node.is_popover_open())
    }

    /// Show the popover `node_id` (`HTMLElement.showPopover()`), adding it to the top layer
    /// above the popovers that are already showing.
    ///
    /// Returns whether the popover was shown by this call: `false` if the element has no
    /// `popover` attribute, is not in the document, or is already showing.
    pub fn show_popover(&mut self, node_id: NodeId) -> bool {
        self.show_popover_from(node_id, None)
    }

    /// Hide the popover `node_id` (`HTMLElement.hidePopover()`). Hiding an `auto` popover also
    /// hides the `auto` popovers shown after it.
    ///
    /// Returns whether the popover was hidden by this call: `false` if it was not showing.
    pub fn hide_popover(&mut self, node_id: NodeId) -> bool {
        if !self.is_popover_open(node_id) {
            return false;
        }
        if self.popover_kind(node_id) == Some(PopoverKind::Auto) {
            self.hide_auto_popovers_above(Some(node_id));
        }
        self.set_popover_open(node_id, false);
        true
    }

    /// Show the popover `node_id` if it is hidden and hide it if it is showing
    /// (`HTMLElement.togglePopover()`). With `force`, only ever show (`Some(true)`) or only
    /// ever hide (`Some(false)`).
    ///
    /// Returns whether the popover is showing afterwards.
    pub fn toggle_popover(&mut self, node_id: NodeId, force: Option<bool>) -> bool {
        match (self.is_popover_open(node_id), force) {
            (true, None | Some(false)) => {
                self.hide_popover(node_id);
            }
            (false, None | Some(true)) => {
                self.show_popover(node_id);
            }
            _ => {}
        }
        self.is_popover_open(node_id)
    }

    fn popover_kind(&self, node_id: NodeId) -> Option<PopoverKind> {
        let element = self.nodes.get(node_id)?.element_data()?;
        element
            .attr(local_name!("popover"))
            .map(PopoverKind::from_attr)
    }

    /// [`show_popover`](Self::show_popover), for a popover shown by the button `invoker`: the
    /// popover that button is in stays open.
    fn show_popover_from(&mut self, node_id: NodeId, invoker: Option<NodeId>) -> bool {
        let Some(kind) = self.popover_kind(node_id) else {
            return false;
        };
        let node = &self.nodes[node_id];
        if !node.flags.is_in_document() || node.is_popover_open() {
            return false;
        }

        // Showing an `auto` popover hides every `auto` popover that is not one of its
        // ancestors: those it is inside, and those its invoker is inside.
        if kind == PopoverKind::Auto {
            let ancestors = [self.nodes[node_id].parent, invoker]
                .map(|start| start.and_then(|id| self.nearest_open_auto_popover(id)));
            let topmost_ancestor = self
                .top_layer
                .iter()
                .rev()
                .copied()
                .find(|id| ancestors.contains(&Some(*id)));
            self.hide_auto_popovers_above(topmost_ancestor);
        }

        self.set_popover_open(node_id, true);
        true
    }

    /// Flip the showing state of a popover: the `:popover-open` state bit, with the restyle
    /// that depends on it, and its place in the top layer.
    fn set_popover_open(&mut self, node_id: NodeId, open: bool) {
        self.damage_node(node_id);
        self.snapshot_node_and(node_id, ElementState::POPOVER_OPEN, |node| {
            if let Some(element) = node.element_data_mut() {
                element.element_state.set(ElementState::POPOVER_OPEN, open);
            }
            // Layout and the paint tree read the state directly (a box moves into or out of
            // the top layer even if no style rule changes with it).
            node.insert_damage(ALL_DAMAGE);
            node.mark_ancestors_dirty();
        });
        self.top_layer.retain(|id| *id != node_id);
        if open {
            self.top_layer.push(node_id);
        }
        self.shell_provider.request_redraw();
    }

    /// Hide the `auto` popovers above `ancestor` in the top layer, topmost first; all of them
    /// if `ancestor` is `None` ("hide all popovers until").
    fn hide_auto_popovers_above(&mut self, ancestor: Option<NodeId>) {
        let first = match ancestor {
            Some(ancestor) => match self.top_layer.iter().position(|id| *id == ancestor) {
                Some(index) => index + 1,
                None => return,
            },
            None => 0,
        };
        let above: Vec<NodeId> = self.top_layer[first..]
            .iter()
            .rev()
            .copied()
            .filter(|id| self.popover_kind(*id) == Some(PopoverKind::Auto))
            .collect();
        for id in above {
            self.set_popover_open(id, false);
        }
    }

    /// The nearest inclusive ancestor of `node_id` that is a showing `auto` popover.
    fn nearest_open_auto_popover(&self, node_id: NodeId) -> Option<NodeId> {
        let mut current = Some(node_id);
        while let Some(id) = current {
            let node = self.nodes.get(id)?;
            if node.is_popover_open() && self.popover_kind(id) == Some(PopoverKind::Auto) {
                return Some(id);
            }
            current = node.parent;
        }
        None
    }

    /// The popover a `popovertarget` button names and what activating the button does to it.
    fn popover_target(&self, button_id: NodeId) -> Option<(NodeId, PopoverTargetAction)> {
        let element = self.nodes.get(button_id)?.element_data()?;
        let is_button = match element.name.local {
            local_name!("button") => true,
            local_name!("input") => matches!(
                element.input_type(),
                Some("button" | "submit" | "reset" | "image")
            ),
            _ => false,
        };
        if !is_button || element.has_attr(local_name!("disabled")) {
            return None;
        }
        let target_id = element.attr(local_name!("popovertarget"))?;
        let target = self.get_element_by_id(target_id)?;
        self.popover_kind(target)?;
        let action = match element.attr(local_name!("popovertargetaction")) {
            Some(action) if action.eq_ignore_ascii_case("show") => PopoverTargetAction::Show,
            Some(action) if action.eq_ignore_ascii_case("hide") => PopoverTargetAction::Hide,
            _ => PopoverTargetAction::Toggle,
        };
        Some((target, action))
    }

    /// The activation behaviour of a button with a `popovertarget` attribute: show, hide or
    /// toggle the popover it names. Returns whether `button_id` is such a button.
    pub(crate) fn activate_popover_target(&mut self, button_id: NodeId) -> bool {
        let Some((target, action)) = self.popover_target(button_id) else {
            return false;
        };
        let is_open = self.is_popover_open(target);
        match action {
            PopoverTargetAction::Show | PopoverTargetAction::Toggle if !is_open => {
                self.show_popover_from(target, Some(button_id));
            }
            PopoverTargetAction::Hide | PopoverTargetAction::Toggle if is_open => {
                self.hide_popover(target);
            }
            _ => {}
        }
        true
    }

    /// The topmost showing `auto` popover a press on `target` counts as being inside: one that
    /// contains it, or one whose `popovertarget` button contains it (so that pressing the
    /// button of an open popover toggles it rather than dismissing and reopening it).
    fn topmost_clicked_popover(&self, target: NodeId) -> Option<NodeId> {
        let clicked = self.nearest_open_auto_popover(target);
        let mut invoked = None;
        let mut current = Some(target);
        while let Some(id) = current {
            if let Some((popover, _)) = self.popover_target(id) {
                invoked = self.nearest_open_auto_popover(popover);
                break;
            }
            current = self.nodes.get(id).and_then(|node| node.parent);
        }
        self.top_layer
            .iter()
            .rev()
            .copied()
            .find(|id| clicked == Some(*id) || invoked == Some(*id))
    }

    /// Light dismiss, first half: remember which popover the pointer was pressed in.
    pub(crate) fn popover_pointerdown(&mut self, target: NodeId) {
        self.popover_pointerdown_target = None;
        if !self.top_layer.is_empty() {
            self.popover_pointerdown_target = Some(self.topmost_clicked_popover(target));
        }
    }

    /// Light dismiss, second half: a press and release in the same popover (or both outside
    /// every popover) hides the `auto` popovers above it.
    pub(crate) fn popover_pointerup(&mut self, target: NodeId) {
        let Some(pressed_in) = self.popover_pointerdown_target.take() else {
            return;
        };
        if self.top_layer.is_empty() || !self.nodes.contains_key(target) {
            return;
        }
        if self.topmost_clicked_popover(target) == pressed_in {
            self.hide_auto_popovers_above(pressed_in);
        }
    }

    /// Escape hides the topmost `auto` popover. Returns whether there was one.
    pub(crate) fn close_topmost_auto_popover(&mut self) -> bool {
        let topmost = self
            .top_layer
            .iter()
            .rev()
            .copied()
            .find(|id| self.popover_kind(*id) == Some(PopoverKind::Auto));
        match topmost {
            Some(id) => self.hide_popover(id),
            None => false,
        }
    }

    /// The `popover` attribute of `node_id` is about to be set to `new_value` (or removed):
    /// a showing popover is hidden if that changes what kind of popover it is.
    pub(crate) fn popover_attribute_will_change(
        &mut self,
        node_id: NodeId,
        new_value: Option<&str>,
    ) {
        if self.is_popover_open(node_id)
            && self.popover_kind(node_id) != new_value.map(PopoverKind::from_attr)
        {
            self.hide_popover(node_id);
        }
    }

    /// `node_id` has left the document: it is no longer showing.
    pub(crate) fn popover_removed_from_document(&mut self, node_id: NodeId) {
        if self.top_layer.is_empty() || !self.nodes[node_id].is_popover_open() {
            return;
        }
        self.top_layer.retain(|id| *id != node_id);
        let node = &mut self.nodes[node_id];
        if let Some(element) = node.element_data_mut() {
            element.element_state.remove(ElementState::POPOVER_OPEN);
        }
        node.insert_damage(ALL_DAMAGE);
    }
}
