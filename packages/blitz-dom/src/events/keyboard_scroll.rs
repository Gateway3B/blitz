//! Scrolling with the keyboard, the default action of a key nothing else used: the arrow
//! keys scroll by a line, Page Up / Page Down and Space (Shift+Space back) by most of the
//! scrollport, Home and End to the start and end. What scrolls is the nearest scroller of
//! the focused element, or else of the element under the pointer, or else the viewport.

use blitz_traits::events::BlitzKeyEvent;
use keyboard_types::{Key, Modifiers, NamedKey};
use markup5ever::local_name;
use style::values::computed::Overflow;
use stylo_taffy::CopyStyleGetters;

use crate::scrolling::{ScrollAmount, ScrollOverflow, ScrollRequest, ScrollSource, ScrollTarget};
use crate::util::Point;
use crate::{BaseDocument, NodeId, ScrollBehavior};

/// How far an arrow key scrolls, in CSS pixels.
const LINE: f64 = 40.0;
/// How much of the scrollport a page scrolls: the rest stays in view for context.
const PAGE: f64 = 0.875;

enum KeyScroll {
    By(Point<f64>),
    /// By this share of the scrollport.
    Pages(f64),
    Start,
    End,
}

impl BaseDocument {
    /// Scrolls for `event` if it is a scrolling key and nothing focused takes it. Returns
    /// whether it was one.
    pub(crate) fn scroll_with_key(&mut self, event: &BlitzKeyEvent) -> bool {
        if !event.state.is_pressed()
            || event
                .modifiers
                .intersects(Modifiers::CONTROL | Modifiers::ALT | Modifiers::META)
        {
            return false;
        }
        let shift = event.modifiers.contains(Modifiers::SHIFT);
        let scroll = match &event.key {
            Key::Named(NamedKey::ArrowDown) => KeyScroll::By(Point { x: 0.0, y: LINE }),
            Key::Named(NamedKey::ArrowUp) => KeyScroll::By(Point { x: 0.0, y: -LINE }),
            Key::Named(NamedKey::ArrowRight) => KeyScroll::By(Point { x: LINE, y: 0.0 }),
            Key::Named(NamedKey::ArrowLeft) => KeyScroll::By(Point { x: -LINE, y: 0.0 }),
            Key::Named(NamedKey::PageDown) => KeyScroll::Pages(PAGE),
            Key::Named(NamedKey::PageUp) => KeyScroll::Pages(-PAGE),
            Key::Character(c) if c == " " => KeyScroll::Pages(if shift { -PAGE } else { PAGE }),
            Key::Named(NamedKey::Home) => KeyScroll::Start,
            Key::Named(NamedKey::End) => KeyScroll::End,
            _ => return false,
        };
        let is_space = matches!(&event.key, Key::Character(c) if c == " ");
        let focus = self.focus_node_id;
        if let Some(focus) = focus
            && self.takes_keys(focus, is_space)
        {
            return false;
        }

        let start = focus.or(self.get_hover_node_id());
        let scroller = start.and_then(|id| self.key_scroller(id));
        let target = scroller.map_or(ScrollTarget::Viewport, ScrollTarget::Node);
        let (current, min, max) = self.scroll_state(target, false);
        let port = match scroller {
            Some(id) => Point {
                x: self.nodes[id].client_width() as f64,
                y: self.nodes[id].client_height() as f64,
            },
            None => {
                let (width, height) = self.viewport().window_size;
                let scale = self.viewport().scale_f64();
                Point {
                    x: width as f64 / scale,
                    y: height as f64 / scale,
                }
            }
        };
        let end = match scroll {
            KeyScroll::By(delta) => Point {
                x: current.x + delta.x,
                y: current.y + delta.y,
            },
            KeyScroll::Pages(share) => Point {
                x: current.x,
                y: current.y + port.y * share,
            },
            KeyScroll::Start => Point {
                x: current.x,
                y: min.y,
            },
            KeyScroll::End => Point {
                x: current.x,
                y: max.y,
            },
        };
        let end = Point {
            x: end.x.clamp(min.x, max.x),
            y: end.y.clamp(min.y, max.y),
        };
        self.scroll(ScrollRequest {
            target,
            amount: ScrollAmount::To(end),
            overflow: ScrollOverflow::Clamp,
            source: ScrollSource::User,
            behavior: ScrollBehavior::Instant,
            interrupt_animation: true,
        });
        if let Some(scroller) = scroller {
            self.note_wheel_scroll(scroller);
        }
        self.shell_provider.request_redraw();
        true
    }

    /// Whether the focused `node` uses keys itself: a text field or text area moves its
    /// caret, a select or range changes its value, and Space activates a control.
    fn takes_keys(&self, node: NodeId, space: bool) -> bool {
        let Some(element) = self.nodes[node].element_data() else {
            return false;
        };
        if element.text_input_data().is_some()
            || element.attr(local_name!("contenteditable")).is_some()
        {
            return true;
        }
        match &*element.name.local {
            "select" => true,
            "input" => {
                matches!(element.input_type(), Some("range"))
                    || (space && !matches!(element.input_type(), Some("hidden")))
            }
            "button" | "summary" | "a" => space,
            "body" | "html" => false,
            _ => space && element.attr(local_name!("role")).is_some(),
        }
    }

    /// The nearest scroll container from `node` up that the user can scroll and that has
    /// somewhere to scroll; `None` for the viewport.
    fn key_scroller(&self, node: NodeId) -> Option<NodeId> {
        let mut current = Some(node);
        while let Some(id) = current {
            let node = &self.nodes[id];
            if node.is_root_element() {
                return None;
            }
            let user_scrolls = |overflow| matches!(overflow, Overflow::Auto | Overflow::Scroll);
            if let Some(style) = node.primary_styles()
                && (user_scrolls(style.clone_overflow_y())
                    || user_scrolls(style.clone_overflow_x()))
                && (node.scroll_height() > node.client_height()
                    || node.scroll_width() > node.client_width())
            {
                return Some(id);
            }
            current = node.parent;
        }
        None
    }
}
