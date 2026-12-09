//! A form a person submits (Enter in its only field, or a submit button)
//! first fires `submit`, cancelable and bubbling, carrying the form's
//! entries. Navigating to its action is the event's default action, which a
//! page that handles the submission itself prevents: without the event, a
//! Dioxus `onsubmit` never ran and g3-ui's search bar did nothing on Enter.

use blitz_dom::{Document, EventDriver, EventHandler};
use blitz_test_harness::{Harness, HarnessOptions, key_event};
use blitz_traits::events::{DomEvent, DomEventData, EventState, KeyState, UiEvent};
use blitz_traits::navigation::{NavigationOptions, NavigationProvider};
use blitz_traits::node_id::NodeId;
use keyboard_types::{Key, Modifiers, NamedKey};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Navigations(Mutex<Vec<String>>);

impl NavigationProvider for Navigations {
    fn navigate_to(&self, options: NavigationOptions) {
        self.0.lock().unwrap().push(options.url.to_string());
    }
}

/// Records each `submit` (with its entries) and prevents it if told to
#[derive(Clone, Default)]
struct Submits {
    seen: Rc<RefCell<Vec<(bool, Vec<(String, String)>)>>>,
    prevent: bool,
}

impl EventHandler for Submits {
    fn handle_event(
        &mut self,
        chain: &[NodeId],
        event: &mut DomEvent,
        _doc: &mut dyn Document,
        event_state: &mut EventState,
    ) {
        if let DomEventData::Submit(data) = &event.data {
            self.seen
                .borrow_mut()
                .push((chain.len() > 1 && event.cancelable, data.entries.clone()));
            if self.prevent {
                event_state.prevent_default();
            }
        }
    }
}

fn page(body: &str) -> (Harness, Arc<Navigations>) {
    let mut harness = Harness::from_html_with(
        &format!("<html><body>{body}</body></html>"),
        HarnessOptions {
            base_url: Some("http://example.com/".to_string()),
            ..Default::default()
        },
    );
    let navigations = Arc::new(Navigations::default());
    harness
        .base_mut()
        .set_navigation_provider(navigations.clone());
    (harness, navigations)
}

fn press_enter(harness: &mut Harness, handler: Submits) {
    let mut doc = harness.base_mut();
    let mut driver = EventDriver::new(&mut *doc, handler);
    for state in [KeyState::Pressed, KeyState::Released] {
        let event = key_event(Key::Named(NamedKey::Enter), state, Modifiers::default());
        let event = match state {
            KeyState::Pressed => UiEvent::KeyDown(event),
            KeyState::Released => UiEvent::KeyUp(event),
        };
        driver.handle_ui_event(event);
    }
    driver.flush_pending_events();
}

const SEARCH: &str =
    r#"<form action="/search"><input id=q name=q type=search value="blender"></form>"#;

#[test]
fn enter_fires_submit_which_a_handler_can_prevent() {
    let (mut harness, navigations) = page(SEARCH);
    harness.click("#q");
    let handler = Submits {
        prevent: true,
        ..Default::default()
    };
    press_enter(&mut harness, handler.clone());
    let seen = handler.seen.borrow().clone();
    assert_eq!(seen.len(), 1, "one submit");
    let (bubbles_and_cancels, entries) = &seen[0];
    assert!(bubbles_and_cancels);
    assert_eq!(entries, &[("q".to_string(), "blender".to_string())]);
    assert!(navigations.0.lock().unwrap().is_empty(), "prevented: no navigation");
}

#[test]
fn a_submit_nobody_prevents_navigates_to_the_action() {
    let (mut harness, navigations) = page(SEARCH);
    harness.click("#q");
    press_enter(&mut harness, Submits::default());
    let navigated = navigations.0.lock().unwrap().clone();
    assert_eq!(navigated, ["http://example.com/search?q=blender"]);
}

#[test]
fn a_submit_button_submits_through_the_event() {
    let (mut harness, navigations) =
        page(r#"<form action="/go"><input name=a value=1><button id=b>Go</button></form>"#);
    harness.click("#b");
    harness.pump();
    let navigated = navigations.0.lock().unwrap().clone();
    assert_eq!(navigated, ["http://example.com/go?a=1"]);
}
