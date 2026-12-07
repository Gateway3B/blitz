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
