//! `:has()` in the shapes application stylesheets use it, restyled after the
//! class, attribute, state and child-list changes an app makes at runtime.
//!
//! `has_selector_invalidation.rs` covers the anchor itself changing style. Here
//! the anchor is mostly not the subject: a class toggled on one element has to
//! restyle a sibling or a descendant of some ancestor of it.

use blitz_dom::{LocalName, NodeId, QualName, ns, qual_name};
use blitz_test_harness::Harness;
use style::color::AbsoluteColor;

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 128, 0];

fn background_of_node(harness: &Harness, id: NodeId) -> [u8; 3] {
    let doc = harness.base();
    let styles = doc.get_node(id).unwrap().primary_styles().unwrap();
    let c = styles
        .get_background()
        .background_color
        .resolve_to_absolute(&AbsoluteColor::BLACK)
        .components;
    [c.0, c.1, c.2].map(|v| (v * 255.0).round() as u8)
}

fn background_of(harness: &Harness, selector: &str) -> [u8; 3] {
    background_of_node(harness, harness.node(selector))
}

fn page(css: &str, body: &str) -> Harness {
    Harness::from_html(&format!(
        "<html><head><style>\
         .t {{ background-color: rgb(255, 0, 0); width: 100px; height: 20px; }} \
         {css}</style></head><body>{body}</body></html>"
    ))
}

fn set_attr(harness: &mut Harness, selector: &str, name: &str, value: &str) {
    let id = harness.node(selector);
    let name = QualName::new(None, ns!(), LocalName::from(name));
    harness.base_mut().mutate().set_attribute(id, name, value);
    harness.pump();
}

fn remove_attr(harness: &mut Harness, selector: &str, name: &str) {
    let id = harness.node(selector);
    let name = QualName::new(None, ns!(), LocalName::from(name));
    harness.base_mut().mutate().clear_attribute(id, name);
    harness.pump();
}

/// An open side sheet shifts the rest of the shell: the class is toggled on
/// the sheet, the style changes on its siblings.
#[test]
fn class_toggle_restyles_siblings_through_the_parent() {
    let mut harness = page(
        ".shell:has(> .sheet.menu.open) > :not(:where(.sheet, .backdrop)) \
         { background-color: rgb(0, 128, 0); }",
        "<div class=shell><div id=sheet class='sheet menu'></div>\
         <div id=content class=t><div id=inner class=t></div></div>\
         <div id=backdrop class='t backdrop'></div></div>",
    );
    assert_eq!(background_of(&harness, "#content"), RED);

    set_attr(&mut harness, "#sheet", "class", "sheet menu open");
    assert_eq!(background_of(&harness, "#content"), GREEN);
    assert_eq!(background_of(&harness, "#inner"), RED);
    assert_eq!(background_of(&harness, "#backdrop"), RED);

    set_attr(&mut harness, "#sheet", "class", "sheet menu");
    assert_eq!(background_of(&harness, "#content"), RED);
}

/// An overlay opened deep inside a region restyles another descendant of the
/// region, keyed on an attribute value rather than its presence.
#[test]
fn attribute_value_change_restyles_a_descendant_of_an_ancestor() {
    let mut harness = page(
        ".region:has(.modal[data-state=\"open\"], .popover) .page \
         { background-color: rgb(0, 128, 0); }",
        "<div class=region><div><div id=page class='t page'></div></div>\
         <div><div><div id=modal class=modal data-state=closed></div></div></div></div>",
    );
    assert_eq!(background_of(&harness, "#page"), RED);

    set_attr(&mut harness, "#modal", "data-state", "open");
    assert_eq!(background_of(&harness, "#page"), GREEN);

    set_attr(&mut harness, "#modal", "data-state", "closed");
    assert_eq!(background_of(&harness, "#page"), RED);

    set_attr(&mut harness, "#modal", "data-state", "open");
    remove_attr(&mut harness, "#modal", "data-state");
    assert_eq!(background_of(&harness, "#page"), RED);
}

/// The document root as the anchor, with `:has()` and `:not(:has())` together.
#[test]
fn root_anchor_with_has_and_not_has() {
    let mut harness = page(
        "body.locked:has(.sheet.open):not(:has(.modal[data-state=open])) .t \
         { background-color: rgb(0, 128, 0); }",
        "<div><div id=sheet class=sheet></div><div id=modal class=modal></div></div>\
         <div><div id=target class=t></div></div>",
    );
    set_attr(&mut harness, "body", "class", "locked");
    assert_eq!(background_of(&harness, "#target"), RED);

    set_attr(&mut harness, "#sheet", "class", "sheet open");
    assert_eq!(background_of(&harness, "#target"), GREEN);

    set_attr(&mut harness, "#modal", "data-state", "open");
    assert_eq!(background_of(&harness, "#target"), RED);

    remove_attr(&mut harness, "#modal", "data-state");
    assert_eq!(background_of(&harness, "#target"), GREEN);

    remove_attr(&mut harness, "body", "class");
    assert_eq!(background_of(&harness, "#target"), RED);
}

/// List rows draw a separator unless a divider follows them.
#[test]
fn next_sibling_insertion_restyles_a_negated_has() {
    let mut harness = page(
        ".item:not(:last-child):not(:has(+ .divider)) { background-color: rgb(0, 128, 0); }",
        "<div id=list><div id=first class='t item'></div><div id=second class='t item'></div></div>",
    );
    assert_eq!(background_of(&harness, "#first"), GREEN);
    let second = harness.node("#second");

    let divider = {
        let mut doc = harness.base_mut();
        let mut mutator = doc.mutate();
        let id = mutator.create_element(qual_name!("div", html), Vec::new());
        mutator.set_attribute(id, qual_name!("class"), "divider");
        mutator.insert_nodes_before(second, &[id]);
        id
    };
    harness.pump();
    assert_eq!(background_of(&harness, "#first"), RED);

    harness.base_mut().mutate().remove_node(divider);
    harness.pump();
    assert_eq!(background_of(&harness, "#first"), GREEN);

    // The same through a class change on the existing next sibling.
    set_attr(&mut harness, "#second", "class", "t item divider");
    assert_eq!(background_of(&harness, "#first"), RED);
}

/// A toolbar sized by how many children it has.
#[test]
fn child_count_in_has_follows_insertions_and_removals() {
    let mut harness = page(
        ".bar:has(> :nth-child(3):last-child) { background-color: rgb(0, 128, 0); } \
         .bar:has(> :nth-child(3):last-child) > i { background-color: rgb(0, 128, 0); }",
        "<div id=bar class='t bar'><i id=one class=t></i><i></i></div>",
    );
    assert_eq!(background_of(&harness, "#bar"), RED);
    let bar = harness.node("#bar");

    let third = {
        let mut doc = harness.base_mut();
        let mut mutator = doc.mutate();
        let id = mutator.create_element(qual_name!("i", html), Vec::new());
        mutator.append_children(bar, &[id]);
        id
    };
    harness.pump();
    assert_eq!(background_of(&harness, "#bar"), GREEN);
    assert_eq!(background_of(&harness, "#one"), GREEN);

    let fourth = {
        let mut doc = harness.base_mut();
        let mut mutator = doc.mutate();
        let id = mutator.create_element(qual_name!("i", html), Vec::new());
        mutator.append_children(bar, &[id]);
        id
    };
    harness.pump();
    assert_eq!(background_of(&harness, "#bar"), RED);
    assert_eq!(background_of(&harness, "#one"), RED);

    harness.base_mut().mutate().remove_node(fourth);
    harness.pump();
    assert_eq!(background_of(&harness, "#bar"), GREEN);
    assert_eq!(background_of(&harness, "#one"), GREEN);

    harness.base_mut().mutate().remove_node(third);
    harness.pump();
    assert_eq!(background_of(&harness, "#bar"), RED);
    assert_eq!(background_of(&harness, "#one"), RED);
}

/// `:has(:empty)` follows a descendant gaining and losing its only child.
#[test]
fn empty_in_has_follows_insertions_and_removals() {
    let mut harness = page(
        ".box:has(.slot:empty) { background-color: rgb(0, 128, 0); }",
        "<div id=box class='t box'><span><span id=slot class=slot></span></span></div>",
    );
    assert_eq!(background_of(&harness, "#box"), GREEN);
    let slot = harness.node("#slot");

    let child = {
        let mut doc = harness.base_mut();
        let mut mutator = doc.mutate();
        let id = mutator.create_element(qual_name!("b", html), Vec::new());
        mutator.append_children(slot, &[id]);
        id
    };
    harness.pump();
    assert_eq!(background_of(&harness, "#box"), RED);

    harness.base_mut().mutate().remove_node(child);
    harness.pump();
    assert_eq!(background_of(&harness, "#box"), GREEN);
}

/// A pressed card dims unless the press is on its info button.
#[test]
fn active_state_inside_a_negated_has() {
    let mut harness = page(
        ".card { background-color: rgb(255, 0, 0); width: 200px; height: 100px; } \
         .info { width: 20px; height: 20px; } \
         .card:active:not(:has(.info:active)) { background-color: rgb(0, 128, 0); }",
        "<div id=card class=card><div id=info class=info></div></div>",
    );
    assert_eq!(background_of(&harness, "#card"), RED);

    harness.mouse_down_at(150.0, 80.0);
    harness.pump();
    assert_eq!(background_of(&harness, "#card"), GREEN);
    harness.mouse_up_at(150.0, 80.0);
    harness.pump();
    assert_eq!(background_of(&harness, "#card"), RED);

    let (x, y) = harness.center_of("#info");
    harness.mouse_down_at(x, y);
    harness.pump();
    assert_eq!(background_of(&harness, "#card"), RED);
    harness.mouse_up_at(x, y);
    harness.pump();
    assert_eq!(background_of(&harness, "#card"), RED);
}

/// A wrapper outlines itself while the field inside it has focus.
#[test]
fn focus_state_inside_has() {
    let mut harness = page(
        ".wrap:has(textarea:focus) { background-color: rgb(0, 128, 0); }",
        "<div id=wrap class='t wrap'><textarea id=field></textarea></div><input id=other>",
    );
    assert_eq!(background_of(&harness, "#wrap"), RED);

    let field = harness.node("#field");
    harness.base_mut().set_focus_to(field);
    harness.pump();
    assert_eq!(background_of(&harness, "#wrap"), GREEN);

    let other = harness.node("#other");
    harness.base_mut().set_focus_to(other);
    harness.pump();
    assert_eq!(background_of(&harness, "#wrap"), RED);
}

fn plain_element(harness: &mut Harness, tag: &str) -> NodeId {
    let name = QualName::new(None, ns!(html), LocalName::from(tag));
    harness.base_mut().mutate().create_element(name, Vec::new())
}

/// `:has(> .x:last-child)` follows siblings that don't match `.x` themselves
/// being added and removed after the one that does.
#[test]
fn edge_child_in_has_follows_other_siblings() {
    let mut harness = page(
        ".box:has(> .x:last-child) { background-color: rgb(0, 128, 0); } \
         .box:has(> .x:first-child) > .t { background-color: rgb(0, 128, 0); }",
        "<div id=box class='t box'><i></i><i id=x class=x></i><i id=target class=t></i></div>",
    );
    assert_eq!(background_of(&harness, "#box"), RED);
    assert_eq!(background_of(&harness, "#target"), RED);
    let (target, first) = (harness.node("#target"), harness.node("#box > i"));

    harness.base_mut().mutate().remove_node(target);
    harness.pump();
    assert_eq!(background_of(&harness, "#box"), GREEN);

    let x = harness.node("#x");
    harness.base_mut().mutate().insert_nodes_after(x, &[target]);
    harness.pump();
    assert_eq!(background_of(&harness, "#box"), RED);

    harness.base_mut().mutate().remove_node(first);
    harness.pump();
    assert_eq!(background_of(&harness, "#target"), GREEN);

    let other = plain_element(&mut harness, "i");
    harness.base_mut().mutate().insert_nodes_before(x, &[other]);
    harness.pump();
    assert_eq!(background_of(&harness, "#target"), RED);
}

/// `:has(.x:nth-child(2))` follows siblings being added and removed before
/// the one that matches `.x`.
#[test]
fn child_index_in_has_follows_earlier_siblings() {
    let mut harness = page(
        ".box:has(.x:nth-child(2)) { background-color: rgb(0, 128, 0); }",
        "<div id=box class='t box'><p><i id=x class=x></i><i></i></p></div>",
    );
    assert_eq!(background_of(&harness, "#box"), RED);
    let x = harness.node("#x");

    let other = plain_element(&mut harness, "i");
    harness.base_mut().mutate().insert_nodes_before(x, &[other]);
    harness.pump();
    assert_eq!(background_of(&harness, "#box"), GREEN);

    harness.base_mut().mutate().remove_node(other);
    harness.pump();
    assert_eq!(background_of(&harness, "#box"), RED);
}

/// Two `:has()` rules on one anchor: the first matches on the anchor's first
/// child, so the rest of the subtree is only ever seen by the second.
#[test]
fn second_has_rule_on_an_anchor_follows_a_deep_class_change() {
    let mut harness = page(
        ".box:has(.x) { color: rgb(0, 0, 255); } \
         .box:has(.y) { background-color: rgb(0, 128, 0); }",
        "<div id=box class='t box'><i class=x></i><div><div><i id=deep></i></div></div></div>",
    );
    assert_eq!(background_of(&harness, "#box"), RED);

    set_attr(&mut harness, "#deep", "class", "y");
    assert_eq!(background_of(&harness, "#box"), GREEN);

    remove_attr(&mut harness, "#deep", "class");
    assert_eq!(background_of(&harness, "#box"), RED);
}
