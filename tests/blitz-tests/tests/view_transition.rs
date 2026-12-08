//! View transitions: `view-transition-name`, and the `::view-transition*`
//! pseudo-elements a transition builds over the page, styled by the page's
//! rules. A named pseudo-element takes the rules for its name and for `*`.

use blitz_test_harness::{Harness, HarnessOptions};
use style::Atom;
use style::selector_parser::PseudoElement;
use style::values::computed::ViewTransitionName;

fn page() -> Harness {
    Harness::from_html_with(
        "<html><head><style>
            #a { view-transition-name: page }
            ::view-transition { z-index: 7 }
            ::view-transition-old(page) { opacity: 0.25 }
            ::view-transition-new(*) { opacity: 0.5 }
            ::view-transition-group(page) { animation-duration: 300ms }
        </style></head><body><div id=a>A</div><div id=b>B</div></body></html>",
        HarnessOptions::default(),
    )
}

fn opacity(harness: &Harness, pseudo: PseudoElement) -> f32 {
    harness
        .base()
        .view_transition_pseudo_style(&pseudo)
        .expect("a style")
        .get_effects()
        .opacity
}

#[test]
fn an_element_takes_its_view_transition_name() {
    let harness = page();
    let name = |selector: &str| {
        let node = harness.node(selector);
        harness
            .base()
            .get_node(node)
            .unwrap()
            .primary_styles()
            .unwrap()
            .slow_clone_view_transition_name()
    };
    assert!(name("#a") != ViewTransitionName::none());
    assert!(name("#b") == ViewTransitionName::none());
}

#[test]
fn a_named_pseudo_element_takes_the_rules_for_its_name() {
    let harness = page();
    assert_eq!(
        opacity(
            &harness,
            PseudoElement::ViewTransitionOld(Atom::from("page"))
        ),
        0.25
    );
    assert_eq!(
        opacity(
            &harness,
            PseudoElement::ViewTransitionOld(Atom::from("other"))
        ),
        1.0
    );
}

#[test]
fn a_rule_for_any_name_applies_to_every_name() {
    let harness = page();
    assert_eq!(
        opacity(
            &harness,
            PseudoElement::ViewTransitionNew(Atom::from("page"))
        ),
        0.5
    );
    assert_eq!(
        opacity(
            &harness,
            PseudoElement::ViewTransitionNew(Atom::from("other"))
        ),
        0.5
    );
}

#[test]
fn the_tree_root_takes_its_rules() {
    let harness = page();
    let style = harness
        .base()
        .view_transition_pseudo_style(&PseudoElement::ViewTransition)
        .unwrap();
    assert_eq!(
        style.get_position().z_index,
        style::values::computed::ZIndex::Integer(7)
    );
}

// A transition: capture, update, animate, end.

fn card_page() -> Harness {
    Harness::from_html_with(
        "<html><head><style>
            body { margin: 0 }
            #card { position: absolute; left: 10px; top: 20px; width: 100px; height: 50px;
                    view-transition-name: card }
        </style></head><body><div id=card></div></body></html>",
        HarnessOptions::default(),
    )
}

/// The group node for `name` in the running transition's tree.
fn group(harness: &Harness, name: &str) -> Option<blitz_dom::NodeId> {
    let document = harness.base();
    let tree = document.view_transition_tree()?;
    document.get_node(tree)?.children.iter().copied().find(|&id| {
        matches!(
            &document.get_node(id).unwrap().element_data().unwrap().special_data,
            blitz_dom::node::SpecialElementData::ViewTransition(PseudoElement::ViewTransitionGroup(n))
                if &**n == name
        )
    })
}

fn move_card(harness: &mut Harness) {
    let card = harness.node("#card");
    harness.base_mut().set_style_property(card, "left", "200px");
    harness
        .base_mut()
        .set_style_property(card, "width", "150px");
    harness.pump();
}

#[test]
fn a_transition_animates_a_named_element_from_its_old_box_to_its_new_one() {
    let mut harness = card_page();
    assert!(harness.base_mut().start_view_transition());
    // The next style and layout pass captures the old state.
    harness.pump();
    let old: Vec<_> = harness.base().view_transition_old_elements();
    assert_eq!(old.len(), 2, "the root and the card");
    // What the painter does at the next frame.
    harness.base().set_view_transition_old_images(Vec::new());
    assert!(harness.base().view_transition_ready_for_update());

    move_card(&mut harness);
    harness.base_mut().view_transition_update_done();
    // One pass captures the new state and builds the tree; the next styles it.
    harness.tick(0.0);
    harness.tick(0.0);
    let card = group(&harness, "card").expect("a group for the card");
    let width = |harness: &Harness| {
        harness
            .base()
            .get_node(card)
            .unwrap()
            .final_layout()
            .size
            .width
    };
    assert_eq!(width(&harness), 100.0, "it starts at the old width");
    harness.tick(0.125);
    let middle = width(&harness);
    assert!(middle > 100.0 && middle < 150.0, "half way it is {middle}");
    assert!(group(&harness, "root").is_some());

    // The default duration is 0.25s.
    harness.tick(0.2);
    harness.tick(0.05);
    assert_eq!(harness.base().view_transition_phase(), None, "it ended");
    assert!(harness.base().view_transition_tree().is_none());
}

#[test]
fn two_elements_with_one_name_skip_the_transition() {
    let mut harness = Harness::from_html_with(
        "<html><body><div style='view-transition-name: x'></div>\
         <div style='view-transition-name: x'></div></body></html>",
        HarnessOptions::default(),
    );
    harness.base_mut().start_view_transition();
    // Found when the old state is captured, at the next pass.
    harness.pump();
    assert_eq!(harness.base().view_transition_phase(), None);
}

#[test]
fn skipping_removes_the_tree() {
    let mut harness = card_page();
    harness.base_mut().start_view_transition();
    move_card(&mut harness);
    harness.base_mut().view_transition_update_done();
    harness.tick(0.0);
    assert!(harness.base().view_transition_tree().is_some());
    harness.base_mut().skip_view_transition();
    harness.pump();
    assert!(harness.base().view_transition_tree().is_none());
    assert_eq!(harness.query("view-transition"), None);
}

#[test]
fn a_running_transition_takes_every_hit_to_the_root() {
    let mut harness = card_page();
    let card = harness.node("#card");
    let root = harness.base().try_root_element().unwrap().id;
    assert_eq!(
        harness.base().hit(30.0, 30.0).map(|hit| hit.node_id),
        Some(card)
    );
    harness.base_mut().start_view_transition();
    assert_eq!(
        harness.base().hit(30.0, 30.0).map(|hit| hit.node_id),
        Some(root)
    );
    harness.base_mut().skip_view_transition();
    assert_eq!(
        harness.base().hit(30.0, 30.0).map(|hit| hit.node_id),
        Some(card)
    );
}

/// The shell paints frames only while the document says it is animating. A transition
/// whose animations have finished is torn down at the next style pass, so until then the
/// document is still animating: otherwise the last frame of the fade stays on screen,
/// drawn from the transition's images, until something else asks for a frame. Natively,
/// Greenside's new-game steps stayed on such a frame for seconds.
#[test]
fn a_transition_keeps_frames_coming_until_it_is_torn_down() {
    let mut harness = card_page();
    harness.base_mut().start_view_transition();
    harness.pump();
    harness.base().set_view_transition_old_images(Vec::new());
    move_card(&mut harness);
    harness.base_mut().view_transition_update_done();
    harness.tick(0.0);
    harness.tick(0.0);
    // The painter's first frame of the tree starts the clock.
    harness.base().note_view_transition_painted();
    harness.tick(0.0);
    // Frames as the shell paints them: one more only while the document is animating.
    let mut frames = 0;
    while harness.base().view_transition_phase().is_some() {
        assert!(
            harness.base().is_animating(),
            "the transition is still up but no frame is asked for (after {frames} frames)"
        );
        harness.tick(0.05);
        frames += 1;
        assert!(frames < 40, "the transition never ended");
    }
    assert!(harness.base().view_transition_tree().is_none());
}
