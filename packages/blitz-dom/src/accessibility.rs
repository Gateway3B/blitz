use crate::{
    BaseDocument, ElementData, Node as BlitzDomNode, NodeData, NodeId as BlitzDomNodeId, local_name,
};
use accesskit::{
    Action, ActionRequest, Invalid, Live, Node as AccessKitNode, NodeId, Rect, Role, Toggled,
    TreeId, TreeInfo, TreeUpdate,
};
use style::properties::longhands::visibility;
use style::values::specified::box_::DisplayOutside;
use stylo_taffy::CopyStyleGetters;

impl BaseDocument {
    /// Carry out an action a screen reader asked for on a node: a click (a double tap in
    /// TalkBack) through [`click`](Self::click), so the node's handlers and its default
    /// action run as for a tap, or moving focus to it. Returns whether anything was done.
    pub fn handle_accessibility_action(&mut self, request: &ActionRequest) -> bool {
        if request.target_tree != TreeId::ROOT {
            return false;
        }
        let target = BlitzDomNodeId::from_u64(request.target_node.0);
        let Some(node) = self.get_node(target) else {
            return false;
        };
        let hidden = std::iter::successors(Some(node), |node| {
            node.parent.and_then(|parent| self.get_node(parent))
        })
        .any(|node| {
            node.is_hidden_from_accessibility_tree()
                || node.attr(local_name!("aria-hidden")) == Some("true")
        });
        if hidden {
            return false;
        }
        match request.action {
            Action::Click if node.supports_accessibility_click() => self.click(target),
            Action::Focus if node.is_focussable() => self.set_focus_to(target),
            _ => false,
        }
    }

    pub fn build_accessibility_tree(&self) -> TreeUpdate {
        let mut nodes = std::collections::HashMap::new();
        let mut window = AccessKitNode::new(Role::Window);
        let mut hidden_nodes = std::collections::HashSet::new();
        let mut labelled_by_nodes = Vec::new();
        let mut described_by_nodes = Vec::new();
        let mut label_nodes = Vec::new();
        // Nodes named by the text inside them: that text is not exposed again.
        let mut named_from_content = std::collections::HashSet::new();

        self.visit(|node_id, node| {
            let in_named = node
                .parent
                .is_some_and(|parent| named_from_content.contains(&parent));
            // Whitespace between elements says nothing, and the text of a node named by
            // its content is already its name.
            if node.is_hidden_from_accessibility_tree()
                || (node.is_text_node()
                    && (in_named || node.text_content().trim_ascii().is_empty()))
                || node
                    .parent
                    .map(|p| hidden_nodes.contains(&p))
                    .unwrap_or(false)
            {
                hidden_nodes.insert(node_id);
                return;
            }
            let parent = node
                .parent
                .and_then(|parent_id| nodes.get_mut(&parent_id))
                .map(|(_, parent)| parent)
                .unwrap_or(&mut window);
            let (id, builder) = self.build_accessibility_node(node, parent);
            if in_named || names_from_content(builder.role()) {
                named_from_content.insert(node_id);
            }

            if node.attr(local_name!("aria-labelledby")).is_some() {
                labelled_by_nodes.push(node_id);
            }
            if node
                .element_data()
                .is_some_and(|element| element.name.local == local_name!("label"))
            {
                label_nodes.push(node_id);
            }
            if node.attr(local_name!("aria-describedby")).is_some() {
                described_by_nodes.push(node_id);
            }
            nodes.insert(node_id, (id, builder));
        });

        let mut label = FlatText::default();
        // A form control's name from its `<label>`: the one naming it by `for`, or the one
        // around it. `aria-label` and `aria-labelledby` (below) take precedence.
        for label_id in label_nodes {
            let label_node = &self.nodes[label_id];
            let target = match label_node.attr(local_name!("for")) {
                Some(for_id) => self
                    .nodes_to_id
                    .get(for_id)
                    .and_then(|ids| ids.first().copied()),
                None => self.first_labelable_descendant(label_id),
            };
            let Some(target) = target else {
                continue;
            };
            if !self.nodes[target].is_labelable()
                || self.nodes[target].attr(local_name!("aria-label")).is_some()
            {
                continue;
            }
            let Some((_, builder)) = nodes.get_mut(&target) else {
                continue;
            };
            label.clear();
            label_node.write_flat_text_content(&mut label);
            if !label.text.is_empty() {
                builder.set_label(label.text.as_str());
                builder.push_labelled_by(NodeId(label_id.as_u64()));
            }
        }

        for node_id in labelled_by_nodes {
            let Some(id_refs) = self.nodes[node_id].attr(local_name!("aria-labelledby")) else {
                continue;
            };
            let Some((id, mut builder)) = nodes.remove(&node_id) else {
                continue;
            };
            let mut has_target = false;
            label.clear();
            for target in self.referenced_dom_ids_to_node_ids(id_refs) {
                if !has_target {
                    builder.clear_labelled_by();
                    has_target = true;
                }
                if target == node_id || nodes.contains_key(&target) {
                    builder.push_labelled_by(NodeId(target.as_u64()));
                }
                self.nodes[target].write_text_alternative(&mut label);
                label.break_word();
            }
            if !label.text.is_empty() {
                builder.set_label(label.text.as_str());
            }
            nodes.insert(node_id, (id, builder));
        }

        for node_id in described_by_nodes {
            let Some(id_refs) = self.nodes[node_id].attr(local_name!("aria-describedby")) else {
                continue;
            };
            let Some((id, mut builder)) = nodes.remove(&node_id) else {
                continue;
            };
            for target in self.referenced_dom_ids_to_node_ids(id_refs) {
                if target == node_id || nodes.contains_key(&target) {
                    builder.push_described_by(NodeId(target.as_u64()));
                }
            }
            nodes.insert(node_id, (id, builder));
        }

        let mut nodes: Vec<_> = nodes
            .into_iter()
            .map(|(_, (id, node))| (id, node))
            .collect();
        nodes.push((NodeId(u64::MAX), window));

        let tree = TreeInfo::new(NodeId(u64::MAX));
        TreeUpdate {
            tree_id: TreeId::ROOT,
            nodes,
            tree: Some(tree),
            focus: NodeId(self.focus_node_id.map(|id| id.as_u64()).unwrap_or(u64::MAX)),
        }
    }

    /// The first form control inside a `<label>`, the one it names when it has no `for`.
    fn first_labelable_descendant(&self, label_id: BlitzDomNodeId) -> Option<BlitzDomNodeId> {
        let mut stack: Vec<_> = self.nodes[label_id]
            .children
            .iter()
            .rev()
            .copied()
            .collect();
        while let Some(id) = stack.pop() {
            let node = &self.nodes[id];
            if node.is_labelable() {
                return Some(id);
            }
            stack.extend(node.children.iter().rev().copied());
        }
        None
    }

    fn referenced_dom_ids_to_node_ids<'a>(
        &'a self,
        nodes_reference: &'a str,
    ) -> impl Iterator<Item = BlitzDomNodeId> + 'a {
        nodes_reference
            .split_ascii_whitespace()
            .filter_map(|dom_id| self.nodes_to_id.get(dom_id)?.first().copied())
    }

    fn build_accessibility_node(
        &self,
        node: &BlitzDomNode,
        parent: &mut AccessKitNode,
    ) -> (NodeId, AccessKitNode) {
        let id = NodeId(node.id.as_u64());

        let mut builder = AccessKitNode::default();
        if let Some(bounds) = self.accessibility_bounds(node) {
            builder.set_bounds(bounds);
        }
        if node.parent.is_none() {
            builder.set_role(Role::Window)
        } else if let Some(element_data) = node.element_data() {
            let name = element_data.name.local.to_string();
            let role_attr = element_data.attr(local_name!("role"));

            // TODO: The roles of elements with strong native semantics cannot be overridden; see
            // https://www.w3.org/TR/wai-aria-1.2/#host_general_conflict.
            let role = role_attr
                .and_then(role_from_name)
                .or_else(|| role_from_element_data(element_data))
                .unwrap_or(Role::Unknown);

            builder.set_role(role);

            if node.supports_accessibility_click() {
                builder.add_action(Action::Click);
            }
            if node.is_focussable() {
                builder.add_action(Action::Focus);
            }
            set_states(&mut builder, node, element_data, role);

            // https://www.w3.org/TR/wai-aria-1.2/#tree_exclusion
            if element_data.attr(local_name!("aria-hidden")) == Some("true") {
                builder.set_hidden();
            }

            if let Some(aria_expanded) = element_data.attr(local_name!("aria-expanded"))
                && let Ok(aria_expanded) = aria_expanded.parse()
            {
                builder.set_expanded(aria_expanded);
            }
            if let crate::node::SpecialElementData::Select(data) = &element_data.special_data {
                builder.set_expanded(data.open);
            }

            if element_data.attr(local_name!("aria-disabled")) == Some("true")
                || node
                    .element_state()
                    .contains(style_dom::ElementState::DISABLED)
            {
                builder.set_disabled();
            }

            if let Some(aria_selected) = element_data.attr(local_name!("aria-selected"))
                && let Ok(aria_selected) = aria_selected.parse()
            {
                builder.set_selected(aria_selected);
            }

            if let Some(aria_label) = element_data.attr(local_name!("aria-label")) {
                builder.set_label(aria_label);
            } else if names_from_content(role) {
                // https://www.w3.org/TR/accname-1.2/#comp_name_from_content
                let mut text = FlatText::default();
                node.write_flat_text_content(&mut text);
                if !text.text.is_empty() {
                    builder.set_label(text.text);
                }
            } else if role == Role::Image
                && let Some(alt) = element_data.attr(local_name!("alt"))
            {
                builder.set_label(alt);
            } else if let Some(title) = element_data.attr(local_name!("title")) {
                builder.set_label(title);
            }
            if let Some(aria_description) = element_data.attr(local_name!("aria-description")) {
                builder.set_description(aria_description);
            }
            if let Some(aria_level) = element_data.attr(local_name!("aria-level"))
                && let Ok(aria_level) = aria_level.parse::<usize>()
                // Accesskit levels are 0-based, while ARIA levels are 1-based
                // See https://docs.rs/accesskit/latest/accesskit/struct.Node.html#method.level
                && let Some(aria_level) = aria_level.checked_sub(1)
            {
                builder.set_level(aria_level);
            } else if let Some(default_level) = default_level_for_tag(&name) {
                builder.set_level(default_level);
            } else if let Some(default_level) = default_level_for_role(role) {
                builder.set_level(default_level);
            }

            builder.set_html_tag(name);
        } else if node.is_text_node() {
            // Static text: AccessKit reads a `Label`'s value as its name. A control's name
            // from its content is set on the control (see `names_from_content`).
            let mut text = FlatText::default();
            text.push(&node.text_content());
            builder.set_role(Role::Label);
            builder.set_value(text.text);
        }

        parent.push_child(id);

        (id, builder)
    }

    /// The node's bounding box in physical pixels relative to the viewport origin,
    /// which is the coordinate space AccessKit expects for `bounds`. Text nodes have
    /// no layout box of their own, so they use their parent element's bounds.
    fn accessibility_bounds(&self, node: &BlitzDomNode) -> Option<Rect> {
        let node_id = if node.is_text_node() {
            node.parent?
        } else if node.is_element() || node.parent.is_none() {
            node.id
        } else {
            return None;
        };
        let rect = self.get_client_bounding_rect(node_id)?;
        let scale = self.viewport().scale_f64();
        Some(Rect::new(
            rect.x * scale,
            rect.y * scale,
            (rect.x + rect.width) * scale,
            (rect.y + rect.height) * scale,
        ))
    }
}

impl BlitzDomNode {
    /// Whether a screen reader can activate the node with a click: a control, a link with
    /// an `href`, or an element whose role is one of those, unless it is disabled.
    fn supports_accessibility_click(&self) -> bool {
        let Some(element) = self.element_data() else {
            return false;
        };
        if self
            .element_state()
            .contains(style_dom::ElementState::DISABLED)
            || element.attr(local_name!("aria-disabled")) == Some("true")
        {
            return false;
        }
        if let Some(role) = element.attr(local_name!("role"))
            && matches!(
                role,
                "button"
                    | "link"
                    | "checkbox"
                    | "radio"
                    | "switch"
                    | "tab"
                    | "menuitem"
                    | "menuitemcheckbox"
                    | "menuitemradio"
                    | "option"
                    | "treeitem"
            )
        {
            return true;
        }
        match &*element.name.local {
            "button" | "summary" | "select" | "option" => true,
            "a" => element.attr(local_name!("href")).is_some(),
            "input" => matches!(
                element.input_type().unwrap_or("text"),
                "button" | "submit" | "reset" | "checkbox" | "radio" | "image" | "color" | "file"
            ),
            _ => false,
        }
    }

    /// A form control a `<label>` can name.
    fn is_labelable(&self) -> bool {
        self.element_data()
            .is_some_and(|element| match &*element.name.local {
                "button" | "meter" | "output" | "progress" | "select" | "textarea" => true,
                "input" => element.input_type() != Some("hidden"),
                _ => false,
            })
    }

    // https://www.w3.org/TR/wai-aria-1.2/#tree_exclusion
    fn is_hidden_from_accessibility_tree(&self) -> bool {
        self.try_stylo_element_data()
            .as_ref()
            .and_then(|s| s.get())
            .and_then(|s| {
                let style = s.styles.get_primary()?;
                Some(
                    style.get_box().get_display().is_none()
                        || style.clone_visibility() != visibility::computed_value::T::Visible,
                )
            })
            .unwrap_or(false)
    }

    fn write_text_alternative(&self, out: &mut FlatText) {
        match self
            .attr(local_name!("aria-label"))
            .filter(|aria_label| !aria_label.trim_ascii().is_empty())
        {
            Some(aria_label) => out.push(aria_label),
            None => self.write_flat_text_content(out),
        }
    }

    fn write_flat_text_content(&self, out: &mut FlatText) {
        match &self.data {
            NodeData::Text(data) => out.push(&data.content),
            NodeData::Element(..) | NodeData::AnonymousBlock(..) => {
                for &child_id in &self.children {
                    let child = self.with(child_id);
                    // A block's text is a word apart from what is around it.
                    let block = child.primary_styles().is_some_and(|style| {
                        style.clone_display().outside() != DisplayOutside::Inline
                    });
                    if block {
                        out.break_word();
                    }
                    child.write_flat_text_content(out);
                    if block {
                        out.break_word();
                    }
                }
            }
            _ => {}
        }
    }
}

#[derive(Default)]
struct FlatText {
    text: String,
    pending_space: bool,
}

impl FlatText {
    fn push(&mut self, text: &str) {
        for (i, word) in text.split(|c: char| c.is_ascii_whitespace()).enumerate() {
            self.pending_space |= i > 0;
            if word.is_empty() {
                continue;
            }
            if self.pending_space && !self.text.is_empty() {
                self.text.push(' ');
            }
            self.pending_space = false;
            self.text.push_str(word);
        }
    }

    fn break_word(&mut self) {
        self.pending_space = true;
    }

    fn clear(&mut self) {
        self.text.clear();
        self.pending_space = false;
    }
}

/// What a screen reader announces about a control's state: checked or pressed, its value
/// (a text field's text, a slider's number), whether it is required or invalid, and how a
/// live region's changes are spoken.
fn set_states(builder: &mut AccessKitNode, node: &BlitzDomNode, element: &ElementData, role: Role) {
    let attr = |name| element.attr(name);
    let state = node.element_state();

    let toggled = |value: &str| match value {
        "true" => Some(Toggled::True),
        "false" => Some(Toggled::False),
        "mixed" => Some(Toggled::Mixed),
        _ => None,
    };
    if let Some(toggled) = attr(local_name!("aria-checked"))
        .or(attr(local_name!("aria-pressed")))
        .and_then(toggled)
    {
        builder.set_toggled(toggled);
    } else if element.name.local == local_name!("input")
        && matches!(role, Role::CheckBox | Role::RadioButton)
    {
        builder.set_toggled(if state.contains(style_dom::ElementState::INDETERMINATE) {
            Toggled::Mixed
        } else {
            state.contains(style_dom::ElementState::CHECKED).into()
        });
    }

    if let Some(input) = element.text_input_data() {
        // The editor holds a password input's mask, not its value.
        builder.set_value(input.editor.text().to_string());
    }
    if let Some(placeholder) = attr(local_name!("placeholder")) {
        builder.set_placeholder(placeholder);
    }

    let number = |name| attr(name).and_then(|value: &str| value.trim().parse::<f64>().ok());
    let (now, min, max) = if attr(local_name!("aria-valuenow")).is_some() {
        (
            number(local_name!("aria-valuenow")),
            number(local_name!("aria-valuemin")),
            number(local_name!("aria-valuemax")),
        )
    } else if matches!(role, Role::Slider | Role::ProgressIndicator | Role::Meter)
        && attr(local_name!("role")).is_none()
    {
        let max = number(local_name!("max"));
        let min = number(local_name!("min"));
        let default_max = if role == Role::Slider { 100.0 } else { 1.0 };
        (
            number(local_name!("value")),
            min.or(Some(0.0)),
            max.or(Some(default_max)),
        )
    } else {
        (None, None, None)
    };
    if let Some(now) = now {
        builder.set_numeric_value(now);
    }
    if let Some(min) = min {
        builder.set_min_numeric_value(min);
    }
    if let Some(max) = max {
        builder.set_max_numeric_value(max);
    }
    if let Some(text) = attr(local_name!("aria-valuetext")) {
        builder.set_value(text);
    }

    if attr(local_name!("aria-required")) == Some("true") || attr(local_name!("required")).is_some()
    {
        builder.set_required();
    }
    match attr(local_name!("aria-invalid")) {
        Some("true") => builder.set_invalid(Invalid::True),
        Some("grammar") => builder.set_invalid(Invalid::Grammar),
        Some("spelling") => builder.set_invalid(Invalid::Spelling),
        _ => {}
    }
    if attr(local_name!("aria-modal")) == Some("true") {
        builder.set_modal();
    }
    let live = match attr(local_name!("aria-live")) {
        Some("polite") => Some(Live::Polite),
        Some("assertive") => Some(Live::Assertive),
        Some("off") => Some(Live::Off),
        _ => match role {
            Role::Status | Role::Log => Some(Live::Polite),
            Role::Alert => Some(Live::Assertive),
            _ => None,
        },
    };
    if let Some(live) = live {
        builder.set_live(live);
    }
    if attr(local_name!("aria-busy")) == Some("true") {
        builder.set_busy();
    }
}

/// Roles whose name comes from the text inside them when nothing else names them.
/// <https://www.w3.org/TR/wai-aria-1.2/#namefromcontent>
fn names_from_content(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::CheckBox
            | Role::Cell
            | Role::ColumnHeader
            | Role::DisclosureTriangle
            | Role::GridCell
            | Role::Heading
            | Role::Link
            | Role::ListBoxOption
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::RadioButton
            | Role::RowHeader
            | Role::Switch
            | Role::Tab
            | Role::Tooltip
            | Role::TreeItem
    )
}

fn role_from_name(name: &str) -> Option<Role> {
    match name {
        "alert" => Some(Role::Alert),
        "alertdialog" => Some(Role::AlertDialog),
        "button" => Some(Role::Button),
        "checkbox" => Some(Role::CheckBox),
        "dialog" => Some(Role::Dialog),
        "gridcell" => Some(Role::GridCell),
        "link" => Some(Role::Link),
        "log" => Some(Role::Log),
        "marquee" => Some(Role::Marquee),
        "menuitem" => Some(Role::MenuItem),
        "menuitemcheckbox" => Some(Role::MenuItemCheckBox),
        "menuitemradio" => Some(Role::MenuItemRadio),
        "option" => Some(Role::ListBoxOption),
        "progressbar" => Some(Role::ProgressIndicator),
        "radio" => Some(Role::RadioButton),
        "switch" => Some(Role::Switch),
        "scrollbar" => Some(Role::ScrollBar),
        "slider" => Some(Role::Slider),
        "spinbutton" => Some(Role::SpinButton),
        "status" => Some(Role::Status),
        "tab" => Some(Role::Tab),
        "tabpanel" => Some(Role::TabPanel),
        "textbox" => Some(Role::TextInput),
        "timer" => Some(Role::Timer),
        "tooltip" => Some(Role::Tooltip),
        "treeitem" => Some(Role::TreeItem),
        "combobox" => Some(Role::ComboBox),
        "grid" => Some(Role::Grid),
        "listbox" => Some(Role::ListBox),
        "menu" => Some(Role::Menu),
        "menubar" => Some(Role::MenuBar),
        "radiogroup" => Some(Role::RadioGroup),
        "tablist" => Some(Role::TabList),
        "tree" => Some(Role::Tree),
        "treegrid" => Some(Role::TreeGrid),
        "article" => Some(Role::Article),
        "columnheader" => Some(Role::ColumnHeader),
        "definition" => Some(Role::Definition),
        "document" => Some(Role::Document),
        "group" => Some(Role::Group),
        "heading" => Some(Role::Heading),
        "img" => Some(Role::Image),
        "list" => Some(Role::List),
        "listitem" => Some(Role::ListItem),
        "math" => Some(Role::Math),
        "note" => Some(Role::Note),
        "region" => Some(Role::Region),
        "row" => Some(Role::Row),
        "rowgroup" => Some(Role::RowGroup),
        "rowheader" => Some(Role::RowHeader),
        "toolbar" => Some(Role::Toolbar),
        "application" => Some(Role::Application),
        "banner" => Some(Role::Banner),
        "complementary" => Some(Role::Complementary),
        "contentinfo" => Some(Role::ContentInfo),
        "form" => Some(Role::Form),
        "main" => Some(Role::Main),
        "navigation" => Some(Role::Navigation),
        "search" => Some(Role::Search),
        _ => None,
    }
}

fn default_level_for_tag(name: &str) -> Option<usize> {
    // Accesskit levels are 0-based, while ARIA levels are 1-based
    // See https://docs.rs/accesskit/latest/accesskit/struct.Node.html#method.level
    match name {
        "h1" => Some(0),
        "h2" => Some(1),
        "h3" => Some(2),
        "h4" => Some(3),
        "h5" => Some(4),
        "h6" => Some(5),
        _ => None,
    }
}

fn default_level_for_role(role: Role) -> Option<usize> {
    match role {
        // ARIA specifies an implicit level of 2 for the heading role. Accesskit levels are 0-based,
        // so this turns into level 1
        Role::Heading => Some(1),
        _ => None,
    }
}

fn role_from_element_data(element_data: &ElementData) -> Option<Role> {
    // <https://www.w3.org/TR/html-aam-1.0/>
    match &*element_data.name.local {
        // Document structure
        "article" => Some(Role::Article),
        "aside" => Some(Role::Complementary),
        "footer" => Some(Role::Footer),
        "header" => Some(Role::Header),
        "main" => Some(Role::Main),
        "nav" => Some(Role::Navigation),
        "search" => Some(Role::Search),
        "section" => Some(Role::Section),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Some(Role::Heading),
        "p" => Some(Role::Paragraph),
        "blockquote" => Some(Role::Blockquote),
        "figure" => Some(Role::Figure),
        "figcaption" | "caption" => Some(Role::Caption),
        "hr" => Some(Role::Splitter),

        // Grouping
        "ul" | "ol" | "menu" => Some(Role::List),
        "li" => Some(Role::ListItem),
        "dl" => Some(Role::DescriptionList),
        "dt" => Some(Role::Term),
        "dd" => Some(Role::Definition),
        "dialog" => Some(Role::Dialog),
        "fieldset" => Some(Role::Group),
        "form" => Some(Role::Form),
        "div" => Some(Role::GenericContainer),

        // Tables
        "table" => Some(Role::Table),
        "thead" | "tbody" | "tfoot" => Some(Role::RowGroup),
        "tr" => Some(Role::Row),
        "td" => Some(Role::Cell),
        "th" => match element_data.attr(local_name!("scope")) {
            Some("row") | Some("rowgroup") => Some(Role::RowHeader),
            _ => Some(Role::ColumnHeader),
        },

        // Interactive
        // An <a> is only a link when it has an href.
        "a" => match element_data.attr(local_name!("href")) {
            Some(_) => Some(Role::Link),
            None => Some(Role::GenericContainer),
        },
        "button" => Some(Role::Button),
        "label" => Some(Role::Label),
        "legend" => Some(Role::Label),
        "select" => match element_data.attr(local_name!("multiple")) {
            Some(_) => Some(Role::ListBox),
            None => Some(Role::ComboBox),
        },
        "option" => Some(Role::ListBoxOption),
        "textarea" => Some(Role::MultilineTextInput),
        "progress" => Some(Role::ProgressIndicator),
        "meter" => Some(Role::Meter),
        "output" => Some(Role::Status),
        "summary" => Some(Role::DisclosureTriangle),

        // Inline semantics
        "code" => Some(Role::Code),
        "em" => Some(Role::Emphasis),
        "strong" => Some(Role::Strong),
        "mark" => Some(Role::Mark),
        "time" => Some(Role::Time),
        // An empty `alt` marks an image as decorative: it's presentational,
        // as `role="none"` is (https://www.w3.org/TR/html-aam-1.0/#el-img-empty-alt).
        "img" => match element_data.attr(local_name!("alt")) {
            Some("") => Some(Role::GenericContainer),
            _ => Some(Role::Image),
        },
        "iframe" => Some(Role::Iframe),

        "input" => match element_data.input_type().unwrap_or("text") {
            "button" | "submit" | "reset" => Some(Role::Button),
            "checkbox" => Some(Role::CheckBox),
            "color" => Some(Role::ColorWell),
            "date" => Some(Role::DateInput),
            "datetime-local" => Some(Role::DateTimeInput),
            "email" => Some(Role::EmailInput),
            "number" => Some(Role::NumberInput),
            "password" => Some(Role::PasswordInput),
            "radio" => Some(Role::RadioButton),
            "range" => Some(Role::Slider),
            "search" => Some(Role::SearchInput),
            "tel" => Some(Role::PhoneNumberInput),
            "time" => Some(Role::TimeInput),
            _ => Some(Role::TextInput),
        },
        _ => None,
    }
}
