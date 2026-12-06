//! `isolation: isolate` is drawn as an offscreen group only when an element
//! inside it blends (`mix-blend-mode`): without one, the group composites to
//! what drawing its content directly gives, and drawing it offscreen doubled
//! the GPU's work on a phone when an app's root was isolated.

use blitz_dom::BaseDocument;
use markup5ever::{LocalName, QualName, ns};

use crate::counting_scene::{CountingScene, document};

const STYLE: &str = "
    .app { isolation: isolate; height: 200px; background: white }
    .child { height: 50px; background: red }
    .multiply { mix-blend-mode: multiply }";

#[test]
fn isolation_with_nothing_blending_draws_no_layer() {
    let mut doc = document(STYLE, r#"<div class="app"><div class="child"></div></div>"#);
    assert_eq!(CountingScene::of(&mut doc).layers, 0);
}

#[test]
fn isolation_around_a_blending_element_draws_the_group() {
    let mut doc = document(
        STYLE,
        r#"<div class="app"><div class="child multiply"></div></div>"#,
    );
    // The isolated group, and the blending element's own layer.
    assert_eq!(CountingScene::of(&mut doc).layers, 2);
}

#[test]
fn an_element_that_starts_blending_isolates_its_ancestor() {
    let mut doc = document(
        STYLE,
        r#"<div class="app"><div id="c" class="child"></div></div>"#,
    );
    assert_eq!(CountingScene::of(&mut doc).layers, 0);

    let id = doc.query_selector("#c").unwrap().unwrap();
    let class = QualName::new(None, ns!(), LocalName::from("class"));
    doc.mutate()
        .set_attribute(id, class.clone(), "child multiply");
    doc.resolve(0.0);
    assert_eq!(CountingScene::of(&mut doc).layers, 2);

    doc.mutate().set_attribute(id, class, "child");
    doc.resolve(0.0);
    assert_eq!(CountingScene::of(&mut doc).layers, 0);
}

#[test]
fn a_removed_blending_element_no_longer_isolates() {
    let mut doc = document(
        STYLE,
        r#"<div class="app"><div id="c" class="child multiply"></div></div>"#,
    );
    let id = doc.query_selector("#c").unwrap().unwrap();
    doc.mutate().remove_and_drop_node(id);
    doc.resolve(0.0);
    let doc: &mut BaseDocument = &mut doc;
    assert_eq!(CountingScene::of(doc).layers, 0);
}
