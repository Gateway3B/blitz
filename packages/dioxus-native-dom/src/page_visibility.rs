//! Whether a window's page can be seen: the counterpart of the web's
//! `document.visibilityState`, for work that should stop while nobody can
//! see or hear the app (music, polling, animation), or run again when it
//! comes back (refetching what may have changed meanwhile).
//!
//! Here rather than in `dioxus-native` so that a library can read it with
//! only the document crate; `dioxus-native` provides the context per window.

use std::cell::Cell;
use std::rc::Rc;

use dioxus_signals::{ReadSignal, ReadableExt, Signal, WritableExt};
use dioxus_vdom::{try_consume_context, use_hook};

/// Why a window's page might not be seen. It is visible when none holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hidden {
    /// Minimized: Windows reports a zero-sized surface.
    pub minimized: bool,
    /// Covered or off screen, where the platform reports it (macOS, iOS, web).
    pub occluded: bool,
    /// The app is in the background (Android, iOS) or its surfaces are gone.
    pub suspended: bool,
}

impl Hidden {
    fn visible(self) -> bool {
        !(self.minimized || self.occluded || self.suspended)
    }
}

/// A window's visibility, provided as a root context.
#[derive(Clone)]
pub struct WindowVisibility {
    visible: Signal<bool>,
    hidden: Rc<Cell<Hidden>>,
}

impl WindowVisibility {
    /// A visible window's. Call it inside the window's runtime.
    // Not `Default`: its signal needs a runtime to live in.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            visible: Signal::new(true),
            hidden: Rc::default(),
        }
    }

    /// Change why the window may be hidden, and update the signal if that
    /// changes whether it is visible.
    pub fn update(&self, change: impl FnOnce(&mut Hidden)) {
        let mut hidden = self.hidden.get();
        change(&mut hidden);
        self.hidden.set(hidden);
        let mut signal = self.visible;
        if *signal.peek() != hidden.visible() {
            signal.set(hidden.visible());
        }
    }
}

/// Whether the current window's page can be seen, as the web's
/// `document.visibilityState == "visible"`.
///
/// It turns false while the window is minimized, while it is occluded on
/// platforms that report that (macOS, iOS and the web; not Windows or
/// Android), and while the app is suspended (Android and iOS in the
/// background), and true again when it comes back. A document without a
/// window (a headless render or test) is always visible.
pub fn use_page_visible() -> ReadSignal<bool> {
    use_hook(|| match try_consume_context::<WindowVisibility>() {
        Some(context) => context.visible.into(),
        None => Signal::new(true).into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus_vdom::{ScopeId, VNode, VirtualDom};

    #[test]
    fn hidden_for_any_reason_and_visible_when_none_remains() {
        let vdom = VirtualDom::new(VNode::empty);
        vdom.in_scope(ScopeId::ROOT, || {
            let visibility = WindowVisibility::new();
            assert!(*visibility.visible.peek());
            visibility.update(|hidden| hidden.minimized = true);
            assert!(!*visibility.visible.peek());
            visibility.update(|hidden| hidden.suspended = true);
            visibility.update(|hidden| hidden.minimized = false);
            assert!(!*visibility.visible.peek(), "still suspended");
            visibility.update(|hidden| hidden.suspended = false);
            assert!(*visibility.visible.peek());
        });
    }
}
