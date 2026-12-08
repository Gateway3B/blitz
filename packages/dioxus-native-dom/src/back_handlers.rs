//! Handlers for the system's Back (Android's back gesture or button, a
//! keyboard's Back key, a mouse's Back side button) and for Forward (the
//! Forward key and side button), which see them before the page does.

use dioxus_vdom::{Runtime, current_scope_id, try_consume_context, use_hook_with_cleanup};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Handler = Rc<RefCell<Box<dyn FnMut() -> bool>>>;

/// The registered Back handlers, oldest first. The window's shell provides it
/// as a root context (Dioxus Native's application) and offers each Back to it.
#[derive(Default)]
pub struct BackHandlers {
    next_id: Cell<u64>,
    handlers: RefCell<Vec<(u64, Handler)>>,
}

impl BackHandlers {
    fn add(&self, handler: impl FnMut() -> bool + 'static) -> u64 {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let handler: Handler = Rc::new(RefCell::new(Box::new(handler)));
        self.handlers.borrow_mut().push((id, handler));
        id
    }

    fn remove(&self, id: u64) {
        self.handlers.borrow_mut().retain(|(other, _)| *other != id);
    }

    /// Offer Back to the handlers, the newest first, until one takes it.
    /// Whether one did.
    ///
    /// The list is copied first: a handler may unmount components, and with
    /// them remove handlers, while it runs.
    pub fn handle(&self) -> bool {
        let handlers: Vec<Handler> = (self.handlers.borrow().iter().rev())
            .map(|(_, handler)| handler.clone())
            .collect();
        handlers.into_iter().any(|handler| {
            // A handler that is somehow running already cannot take it again.
            handler.try_borrow_mut().is_ok_and(|mut handler| handler())
        })
    }
}

/// The registered Forward handlers: a keyboard's Forward key or a mouse's
/// Forward side button, offered to the app before the page as Back is.
#[derive(Default)]
pub struct ForwardHandlers(BackHandlers);

impl ForwardHandlers {
    /// Offer Forward to the handlers, the newest first, until one takes it.
    /// Whether one did.
    pub fn handle(&self) -> bool {
        self.0.handle()
    }
}

/// The registered handlers for a window's close button (or Alt+F4, or the
/// taskbar's Close), offered the close before the window goes.
#[derive(Default)]
pub struct CloseHandlers(BackHandlers);

impl CloseHandlers {
    /// Offer the close to the handlers, the newest first, until one takes it.
    /// Whether one did; the window stays open if so.
    pub fn handle(&self) -> bool {
        self.0.handle()
    }
}

/// Take the system's Back (Android's back gesture or button, a keyboard's
/// Back key, a mouse's Back side button) before the page does.
///
/// Handlers run newest first. One that returns `true` has handled Back, and
/// neither the others nor the page see it; start any navigation from it with
/// `spawn`, as it runs outside an event. When none takes it, the page's
/// default runs: Blitz closes an open popover, and otherwise the app goes to
/// the background, as Android does with a Back nothing handled.
///
/// The handler is the one from the first render: read what it needs (a
/// signal, the router's navigator) when it runs. Outside a window (a
/// headless document) it is never called.
pub fn use_back_handler(handler: impl FnMut() -> bool + 'static) {
    use_handler::<BackHandlers>(handler, |handlers| handlers);
}

/// Take Forward (a keyboard's Forward key, a mouse's Forward side button)
/// before the page does, as [`use_back_handler`] takes Back. When none takes
/// it, the page sees it as a key or a button press.
pub fn use_forward_handler(handler: impl FnMut() -> bool + 'static) {
    use_handler::<ForwardHandlers>(handler, |handlers| &handlers.0);
}

/// Hold a window's close (its close button, Alt+F4, the taskbar's Close)
/// before the window goes, as an app does that must save first. A handler that
/// returns `true` keeps the window open: hide it, save, and end the process (or
/// show the window again) itself. Handlers run newest first; with none taking
/// it the window closes, and the app ends with its last window.
pub fn use_close_handler(handler: impl FnMut() -> bool + 'static) {
    use_handler::<CloseHandlers>(handler, |handlers| &handlers.0);
}

fn use_handler<T: 'static>(handler: impl FnMut() -> bool + 'static, list: fn(&T) -> &BackHandlers) {
    let runtime = Runtime::current();
    let scope_id = current_scope_id();
    use_hook_with_cleanup(
        move || {
            let mut handler = handler;
            let handlers = try_consume_context::<Rc<T>>()?;
            let id = list(&handlers).add(move || runtime.in_scope(scope_id, &mut handler));
            Some((handlers, id))
        },
        move |registered| {
            if let Some((handlers, id)) = registered {
                list(&handlers).remove(id);
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_handler_that_takes_back_wins() {
        let handlers = BackHandlers::default();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = |name: &'static str, takes: bool| {
            let seen = seen.clone();
            move || {
                seen.borrow_mut().push(name);
                takes
            }
        };
        handlers.add(log("router", true));
        let sheet = handlers.add(log("sheet", false));
        assert!(handlers.handle());
        assert_eq!(*seen.borrow(), ["sheet", "router"]);

        seen.borrow_mut().clear();
        handlers.remove(sheet);
        handlers.add(log("dialog", true));
        assert!(handlers.handle());
        assert_eq!(*seen.borrow(), ["dialog"]);
    }

    #[test]
    fn nothing_taking_back_lets_the_page_have_it() {
        let handlers = BackHandlers::default();
        assert!(!handlers.handle());
        handlers.add(|| false);
        assert!(!handlers.handle());
    }

    #[test]
    fn forward_has_its_own_handlers() {
        let back = BackHandlers::default();
        let forward = ForwardHandlers::default();
        back.add(|| true);
        assert!(!forward.handle());
        forward.0.add(|| true);
        assert!(forward.handle());
    }
}
