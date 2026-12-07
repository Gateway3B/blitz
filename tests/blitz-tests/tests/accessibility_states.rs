//! What a screen reader is told about controls (where they are, their state, their name
//! from a `<label>`) and what it can do with them (a click, focus).

use accesskit::{
    Action, ActionRequest, Invalid, Live, Node as AccessKitNode, NodeId, Toggled, TreeId,
};
use blitz_dom::{Document, DocumentConfig, FontContext};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::shell::{ColorScheme, Viewport};
use std::sync::Arc;

const HTML: &str = r#"<html><body style="margin:0">
    <div id="box" style="margin: 20px 0 0 10px; width: 300px; height: 100px">some text</div>
    <button id="button"><span>Go</span> <b>now</b></button>
    <p id="para">Some <em>static</em> text</p>
    <button id="card"><div>DAILY</div><div>0 of 3 today</div></button>
    <button id="disabled" disabled>No</button>
    <div id="fake" role="button">Fake</div>
    <div id="plain">Plain</div>
    <input id="check" type="checkbox" checked>
    <div id="pressed" role="button" aria-pressed="false">Bold</div>
    <label for="email">Email address</label>
    <input id="email" type="email" value="a@b.c" placeholder="you@example.com" required aria-invalid="true">
    <label>Name <input id="name"></label>
    <div id="slider" role="slider" aria-valuenow="30" aria-valuemin="0" aria-valuemax="50" aria-valuetext="30 percent"></div>
    <progress id="progress" value="0.25"></progress>
    <div id="status" role="status">Saved</div>
    <img id="img" alt="A cat" src="data:,">
</body></html>"#;

fn doc() -> HtmlDocument {
    let mut doc = HtmlDocument::from_html(
        HTML,
        DocumentConfig {
            viewport: Some(Viewport::new(800, 600, 2.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            font_ctx: Some(FontContext::new()),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    doc
}

fn id_of(doc: &HtmlDocument, id: &str) -> blitz_dom::NodeId {
    doc.get_element_by_id(id).unwrap()
}

fn node(doc: &HtmlDocument, id: &str) -> AccessKitNode {
    let target = NodeId(id_of(doc, id).as_u64());
    doc.build_accessibility_tree()
        .nodes
        .into_iter()
        .find(|(node_id, _)| *node_id == target)
        .unwrap()
        .1
}

fn request(doc: &HtmlDocument, id: &str, action: Action) -> ActionRequest {
    ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: NodeId(id_of(doc, id).as_u64()),
        data: None,
    }
}

#[test]
fn nodes_have_their_border_box_in_physical_pixels() {
    let doc = doc();
    let bounds = node(&doc, "box").bounds().unwrap();
    assert_eq!((bounds.x0, bounds.y0), (20.0, 40.0));
    assert_eq!((bounds.width(), bounds.height()), (600.0, 200.0));
}

#[test]
fn controls_and_control_roles_can_be_clicked() {
    let doc = doc();
    assert!(node(&doc, "button").supports_action(Action::Click));
    assert!(node(&doc, "fake").supports_action(Action::Click));
    assert!(node(&doc, "check").supports_action(Action::Click));
    assert!(!node(&doc, "plain").supports_action(Action::Click));
    assert!(!node(&doc, "disabled").supports_action(Action::Click));
    assert!(node(&doc, "disabled").is_disabled());
    assert!(node(&doc, "email").supports_action(Action::Focus));
}

#[test]
fn checked_and_pressed_states() {
    let doc = doc();
    assert_eq!(node(&doc, "check").toggled(), Some(Toggled::True));
    assert_eq!(node(&doc, "pressed").toggled(), Some(Toggled::False));
}

#[test]
fn a_click_from_a_screen_reader_toggles_a_checkbox() {
    let mut doc = doc();
    let request = request(&doc, "check", Action::Click);
    assert!(doc.handle_accessibility_action(&request));
    doc.poll(None);
    doc.resolve(0.0);
    assert_eq!(node(&doc, "check").toggled(), Some(Toggled::False));

    let request = self::request(&doc, "disabled", Action::Click);
    assert!(!doc.handle_accessibility_action(&request));
}

#[test]
fn focus_from_a_screen_reader() {
    let mut doc = doc();
    let request = request(&doc, "name", Action::Focus);
    assert!(doc.handle_accessibility_action(&request));
    assert_eq!(doc.get_focussed_node_id(), Some(id_of(&doc, "name")));
}

#[test]
fn form_fields_are_named_by_their_label() {
    let doc = doc();
    let email = node(&doc, "email");
    assert_eq!(email.label(), Some("Email address"));
    assert_eq!(email.value(), Some("a@b.c"));
    assert_eq!(email.placeholder(), Some("you@example.com"));
    assert!(email.is_required());
    assert_eq!(email.invalid(), Some(Invalid::True));
    assert_eq!(node(&doc, "name").label(), Some("Name"));
}

#[test]
fn values_of_ranges() {
    let doc = doc();
    let slider = node(&doc, "slider");
    assert_eq!(slider.numeric_value(), Some(30.0));
    assert_eq!(slider.min_numeric_value(), Some(0.0));
    assert_eq!(slider.max_numeric_value(), Some(50.0));
    assert_eq!(slider.value(), Some("30 percent"));
    let progress = node(&doc, "progress");
    assert_eq!(progress.numeric_value(), Some(0.25));
    assert_eq!(progress.max_numeric_value(), Some(1.0));
}

#[test]
fn live_regions_and_image_names() {
    let doc = doc();
    assert_eq!(node(&doc, "status").live(), Some(Live::Polite));
    assert_eq!(node(&doc, "img").label(), Some("A cat"));
}

#[test]
fn controls_are_named_by_the_text_inside_and_text_is_read() {
    let doc = doc();
    assert_eq!(node(&doc, "button").label(), Some("Go now"));
    // Blocks inside are words apart, and their text is not exposed a second time.
    assert_eq!(node(&doc, "card").label(), Some("DAILY 0 of 3 today"));
    let tree = doc.build_accessibility_tree();
    let labels: Vec<_> = tree
        .nodes
        .iter()
        .filter_map(|(_, node)| node.value())
        .collect();
    assert!(!labels.contains(&"DAILY"));
    // A paragraph is not named by its text: its text nodes are read themselves, as labels.
    assert_eq!(node(&doc, "para").label(), None);
    let tree = doc.build_accessibility_tree();
    let para = NodeId(id_of(&doc, "para").as_u64());
    let (_, para_node) = tree.nodes.iter().find(|(id, _)| *id == para).unwrap();
    let first = para_node.children()[0];
    let (_, text) = tree.nodes.iter().find(|(id, _)| *id == first).unwrap();
    assert_eq!(text.role(), accesskit::Role::Label);
    assert_eq!(text.value(), Some("Some"));
}
