//! An `<img>` fires `load` when its image has loaded and `error` when it could not be
//! fetched or decoded. Dioxus Native components get them as `onload` and `onerror`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use blitz_dom::{Document, EventDriver, EventHandler, LocalName, NodeId, QualName, ns};
use blitz_html::HtmlDocument;
use blitz_test_harness::{Harness, HarnessOptions};
use blitz_traits::events::{DomEvent, EventState};
use blitz_traits::net::{NetHandler, NetProvider, Request};
use dioxus_core::prelude::*;

/// A 1x1 opaque white PNG.
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 248, 15, 4, 0, 9, 251, 3,
    253, 251, 94, 107, 43, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

/// Holds every request until `flush`, then serves `*.png` as a PNG and `*.txt` as bytes
/// that are no image, and fails the rest. A URL under `/moved/` answers from `/cdn/`, as a
/// redirect does.
#[derive(Default)]
struct Net(Mutex<Vec<(String, Box<dyn NetHandler>)>>);

impl Net {
    fn flush(&self) {
        for (url, handler) in std::mem::take(&mut *self.0.lock().unwrap()) {
            if url.ends_with(".png") {
                handler.bytes(url.replace("/moved/", "/cdn/"), PNG.to_vec().into());
            } else if url.ends_with(".txt") {
                handler.bytes(url, b"not an image".to_vec().into());
            } else {
                handler.error(url, "404".into());
            }
        }
    }
}

impl NetProvider for Net {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        self.0
            .lock()
            .unwrap()
            .push((request.url.to_string(), handler));
    }
}

fn options(net: &Arc<Net>) -> HarnessOptions {
    HarnessOptions {
        base_url: Some("http://example.com/".to_string()),
        net_provider: Some(net.clone()),
        ..Default::default()
    }
}

fn load(body: &str) -> (Harness<HtmlDocument>, Arc<Net>) {
    let net = Arc::new(Net::default());
    let html = format!("<html><body>{body}</body></html>");
    (Harness::from_html_with(&html, options(&net)), net)
}

#[derive(Clone, Default)]
struct RecordingHandler(Rc<RefCell<Vec<(NodeId, String)>>>);

impl EventHandler for RecordingHandler {
    fn handle_event(
        &mut self,
        chain: &[NodeId],
        event: &mut DomEvent,
        _doc: &mut dyn Document,
        _event_state: &mut EventState,
    ) {
        assert_eq!(chain, [event.target], "{} does not bubble", event.name());
        assert!(!event.cancelable);
        self.0
            .borrow_mut()
            .push((event.target, event.name().to_string()));
    }
}

/// Resolve the document, which takes in the responses delivered since the last time, and
/// return the events that queued.
fn events(harness: &mut Harness<HtmlDocument>) -> Vec<(NodeId, String)> {
    let mut doc = harness.base_mut();
    doc.resolve(0.0);
    let handler = RecordingHandler::default();
    EventDriver::new(&mut *doc, handler.clone()).flush_pending_events();
    handler.0.take()
}

fn set_src(harness: &mut Harness<HtmlDocument>, node_id: NodeId, src: &str) {
    let name = QualName::new(None, ns!(), LocalName::from("src"));
    harness
        .base_mut()
        .mutate()
        .set_attribute(node_id, name, src);
}

fn event(node_id: NodeId, name: &str) -> (NodeId, String) {
    (node_id, name.to_string())
}

#[test]
fn a_loaded_image_fires_load_once() {
    // The background image is the same file, and fires nothing
    let (mut harness, net) =
        load(r#"<img id="img" src="a.png"><div style="background-image: url(a.png)">x</div>"#);
    let img = harness.node("#img");
    assert_eq!(events(&mut harness), []);

    net.flush();
    assert_eq!(events(&mut harness), [event(img, "load")]);
    assert_eq!(events(&mut harness), []);
}

#[test]
fn a_redirected_image_loads() {
    let (mut harness, net) = load(r#"<img id="img" src="moved/a.png">"#);
    let img = harness.node("#img");
    net.flush();
    assert_eq!(events(&mut harness), [event(img, "load")]);
    let doc = harness.base();
    let element = doc.get_node(img).unwrap().element_data().unwrap();
    assert!(
        element.raster_image_data().is_some(),
        "the image is not shown"
    );
}

#[test]
fn a_failed_fetch_and_an_undecodable_image_fire_error() {
    let (mut harness, net) =
        load(r#"<img id="missing" src="missing.gif"><img id="text" src="a.txt"><img id="none">"#);
    let missing = harness.node("#missing");
    let text = harness.node("#text");

    net.flush();
    assert_eq!(
        events(&mut harness),
        [event(missing, "error"), event(text, "error")]
    );

    // So does a `src` with nothing to fetch
    set_src(&mut harness, text, "");
    assert_eq!(events(&mut harness), [event(text, "error")]);
}

#[test]
fn changing_src_fires_again() {
    let (mut harness, net) = load(r#"<img id="img" src="a.png">"#);
    let img = harness.node("#img");
    net.flush();
    assert_eq!(events(&mut harness), [event(img, "load")]);

    set_src(&mut harness, img, "b.png");
    net.flush();
    assert_eq!(events(&mut harness), [event(img, "load")]);

    set_src(&mut harness, img, "missing.gif");
    net.flush();
    assert_eq!(events(&mut harness), [event(img, "error")]);

    // An image that has loaded before is not fetched again
    set_src(&mut harness, img, "a.png");
    assert_eq!(events(&mut harness), [event(img, "load")]);
}

#[test]
fn a_stale_response_fires_nothing() {
    let (mut harness, net) = load(
        r#"<img id="changed" src="old.png"><img id="failing" src="old.gif"><img id="removed" src="removed.png">"#,
    );
    let changed = harness.node("#changed");
    let failing = harness.node("#failing");
    let removed = harness.node("#removed");

    // The first responses arrive after the `src` has changed or the element has gone
    set_src(&mut harness, changed, "new.png");
    set_src(&mut harness, failing, "new.gif");
    harness.base_mut().mutate().remove_node(removed);
    net.flush();
    assert_eq!(
        events(&mut harness),
        [event(changed, "load"), event(failing, "error")]
    );
}

#[test]
fn dioxus_onload_and_onerror() {
    fn app() -> Element {
        let mut good = use_signal(String::new);
        let mut bad = use_signal(String::new);
        rsx! {
            img {
                src: "a.png",
                onload: move |event| good.set(format!("load {}", event.load_error())),
                onerror: move |event| good.set(format!("error {}", event.load_error())),
            }
            img {
                src: "a.txt",
                onload: move |event| bad.set(format!("load {}", event.load_error())),
                onerror: move |event| bad.set(format!("error {}", event.load_error())),
            }
            div { id: "good", "{good}" }
            div { id: "bad", "{bad}" }
        }
    }

    let net = Arc::new(Net::default());
    let mut harness = Harness::from_vdom(VirtualDom::new(app), options(&net));
    assert_eq!(harness.text_content("#good"), "");

    net.flush();
    harness.pump();
    assert_eq!(harness.text_content("#good"), "load false");
    assert_eq!(harness.text_content("#bad"), "error true");
}
