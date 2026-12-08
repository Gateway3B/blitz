use blitz_shell::{BlitzApplication, BlitzShellProxy, View};
use dioxus_history::{History, MemoryHistory};
use dioxus_signals::Signal;
use dioxus_vdom::{ScopeId, provide_context, try_consume_context};
use std::rc::Rc;
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

#[cfg(target_os = "macos")]
use winit::platform::macos::ApplicationHandlerExtMacOS;

use crate::DioxusNativeWindowRenderer;
#[cfg(feature = "devtools")]
use crate::KeyboardShortcut;
use crate::color_scheme::{ColorScheme, WindowColorScheme};
use crate::event_handlers::WindowEventHandlers;
use crate::{BlitzShellEvent, DioxusDocument, WindowConfig, contexts::DioxusNativeDocument};
use dioxus_native_dom::{BackHandlers, CloseHandlers, ForwardHandlers};
use dioxus_native_dom::{Hidden, WindowVisibility};
#[cfg(feature = "devtools")]
use winit::keyboard::{ModifiersState, PhysicalKey};

/// Dioxus-native specific event type
pub enum DioxusNativeEvent {
    /// A hotreload event, basically telling us to update our templates.
    #[cfg(all(feature = "hot-reload", debug_assertions))]
    DevserverEvent(dioxus_devtools::DevserverMsg),

    /// Create a new head element from the Link and Title elements
    ///
    /// todo(jon): these should probabkly be synchronous somehow
    CreateHeadElement {
        window: WindowId,
        name: String,
        attributes: Vec<(String, String)>,
        contents: Option<String>,
    },

    /// Override a window's color scheme, or follow the system theme again with `None`
    SetColorScheme {
        window: WindowId,
        scheme: Option<ColorScheme>,
    },
}

pub struct DioxusNativeApplication {
    pending_window: Option<WindowConfig<DioxusNativeWindowRenderer>>,
    inner: BlitzApplication<DioxusNativeWindowRenderer>,
    event_handlers: Rc<WindowEventHandlers>,
    back_handlers: Rc<BackHandlers>,
    forward_handlers: Rc<ForwardHandlers>,
    close_handlers: Rc<CloseHandlers>,
    /// The Back or Forward keys and side buttons whose press the app's
    /// handlers took, so their release is swallowed too.
    history_taken: HistoryInputs,
    #[cfg(feature = "devtools")]
    devtools_shortcuts: DevtoolsShortcuts,
}

/// The state of [`Config::with_devtools_shortcuts`](crate::Config::with_devtools_shortcuts)
#[cfg(feature = "devtools")]
#[derive(Default)]
struct DevtoolsShortcuts {
    shortcuts: Vec<KeyboardShortcut>,
    modifiers: ModifiersState,
    /// A key whose press triggered a shortcut, whose release is also swallowed
    pressed: Option<PhysicalKey>,
}

impl DioxusNativeApplication {
    pub fn new(
        proxy: BlitzShellProxy,
        event_queue: std::sync::mpsc::Receiver<BlitzShellEvent>,
        config: WindowConfig<DioxusNativeWindowRenderer>,
    ) -> Self {
        Self {
            pending_window: Some(config),
            inner: BlitzApplication::new(proxy, event_queue),
            event_handlers: Rc::new(WindowEventHandlers::default()),
            back_handlers: Rc::new(BackHandlers::default()),
            forward_handlers: Rc::new(ForwardHandlers::default()),
            close_handlers: Rc::new(CloseHandlers::default()),
            history_taken: HistoryInputs::default(),
            #[cfg(feature = "devtools")]
            devtools_shortcuts: DevtoolsShortcuts::default(),
        }
    }

    /// Open devtools on a window's document when one of `shortcuts` is pressed
    #[cfg(feature = "devtools")]
    pub(crate) fn set_devtools_shortcuts(&mut self, shortcuts: Vec<KeyboardShortcut>) {
        self.devtools_shortcuts.shortcuts = shortcuts;
    }

    /// Open devtools on the window's document if `event` presses one of the
    /// devtools shortcuts. Returns whether the event was consumed: the key's
    /// press and release aren't delivered to the app.
    #[cfg(feature = "devtools")]
    fn handle_devtools_shortcut(&mut self, window_id: WindowId, event: &WindowEvent) -> bool {
        let state = &mut self.devtools_shortcuts;
        match event {
            WindowEvent::ModifiersChanged(modifiers) => state.modifiers = modifiers.state(),
            WindowEvent::KeyboardInput { event, .. } if !event.state.is_pressed() => {
                if state.pressed == Some(event.physical_key) {
                    state.pressed = None;
                    return true;
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let triggered = state
                    .shortcuts
                    .iter()
                    .any(|shortcut| shortcut.matches(state.modifiers, event.physical_key));
                if triggered && let Some(window) = self.inner.windows.get(&window_id) {
                    // Key repeats of a shortcut are swallowed without reopening
                    if !event.repeat {
                        let doc_id = window.doc.inner().id();
                        self.inner.open_devtools(doc_id);
                    }
                    self.devtools_shortcuts.pressed = Some(event.physical_key);
                    return true;
                }
            }
            _ => {}
        }
        false
    }

    pub fn add_window(&mut self, window_config: WindowConfig<DioxusNativeWindowRenderer>) {
        self.inner.add_window(window_config);
    }

    fn handle_dioxus_native_event(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        event: &DioxusNativeEvent,
    ) {
        match event {
            #[cfg(all(feature = "hot-reload", debug_assertions))]
            DioxusNativeEvent::DevserverEvent(event) => match event {
                dioxus_devtools::DevserverMsg::HotReload(hotreload_message) => {
                    for window in self.inner.windows.values_mut() {
                        let doc = window.downcast_doc_mut::<DioxusDocument>();

                        // Apply changes to vdom
                        dioxus_devtools::apply_changes(&doc.vdom, hotreload_message);

                        // Reload changed assets
                        for asset_path in &hotreload_message.assets {
                            if let Some(url) = asset_path.to_str() {
                                doc.inner.borrow_mut().reload_resource_by_href(url);
                            }
                        }

                        window.poll();
                    }
                }
                dioxus_devtools::DevserverMsg::Shutdown => event_loop.exit(),
                dioxus_devtools::DevserverMsg::FullReloadStart => {}
                dioxus_devtools::DevserverMsg::FullReloadFailed => {}
                dioxus_devtools::DevserverMsg::FullReloadCommand => {}
                _ => {}
            },

            DioxusNativeEvent::CreateHeadElement {
                name,
                attributes,
                contents,
                window,
            } => {
                if let Some(window) = self.inner.windows.get_mut(window) {
                    let doc = window.downcast_doc_mut::<DioxusDocument>();
                    doc.create_head_element(name, attributes, contents);
                    window.poll();
                }
            }

            DioxusNativeEvent::SetColorScheme { window, scheme } => {
                if let Some(window) = self.inner.windows.get_mut(window) {
                    window.set_theme_override(scheme.map(Into::into));
                    sync_color_scheme(window);
                }
            }

            // Suppress unused variable warning
            #[cfg(not(all(feature = "hot-reload", debug_assertions)))]
            #[allow(unreachable_patterns)]
            _ => {
                let _ = event_loop;
                let _ = event;
            }
        }
    }
}

impl ApplicationHandler for DioxusNativeApplication {
    #[cfg(target_os = "macos")]
    fn macos_handler(&mut self) -> Option<&mut dyn ApplicationHandlerExtMacOS> {
        self.inner.macos_handler()
    }

    fn resumed(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.inner.resumed(event_loop);
        self.set_suspended(false);
    }

    fn suspended(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.set_suspended(true);
        self.inner.suspended(event_loop);
    }

    fn destroy_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.set_suspended(true);
        self.inner.destroy_surfaces(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.inner.about_to_wait(event_loop);
    }

    fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        #[cfg(feature = "tracing")]
        tracing::debug!("Injecting document provider into all windows");

        // Windows that lost their surfaces have them again.
        self.set_suspended(false);

        if let Some(config) = self.pending_window.take() {
            let mut window = View::init(config, event_loop, &self.inner.proxy);
            let winit_window = Arc::clone(&window.window);
            let renderer = window.renderer.clone();
            let window_id = window.window_id();
            let color_scheme = ColorScheme::from(window.current_theme());
            let proxy = self.inner.proxy.clone();
            let doc = window.downcast_doc_mut::<DioxusDocument>();

            doc.vdom.in_scope(ScopeId::ROOT, || {
                provide_context(WindowColorScheme {
                    scheme: Signal::new(color_scheme),
                    proxy,
                    window: window_id,
                });
                provide_context(WindowVisibility::new());
                let shared: Rc<dyn dioxus_document::Document> = Rc::new(DioxusNativeDocument::new(
                    self.inner.proxy.clone(),
                    window_id,
                ));
                provide_context(shared);
                provide_context(self.event_handlers.clone());
                provide_context(self.back_handlers.clone());
                provide_context(self.forward_handlers.clone());
                provide_context(self.close_handlers.clone());
            });

            // Add shell provider
            let shell_provider = doc.inner.borrow().shell_provider.clone();
            doc.vdom
                .in_scope(ScopeId::ROOT, move || provide_context(shell_provider));

            // Add history
            let history_provider: Rc<dyn History> = Rc::new(MemoryHistory::default());
            doc.vdom
                .in_scope(ScopeId::ROOT, move || provide_context(history_provider));

            // Add renderer
            doc.vdom
                .in_scope(ScopeId::ROOT, move || provide_context(renderer));

            // Add winit window
            doc.vdom
                .in_scope(ScopeId::ROOT, move || provide_context(winit_window));

            // Queue rebuild
            doc.initial_build();

            // And then request redraw
            window.request_redraw();

            // todo(jon): we should actually mess with the pending windows instead of passing along the contexts
            self.inner.windows.insert(window_id, window);
        }

        self.inner.can_create_surfaces(event_loop);
    }

    fn new_events(&mut self, event_loop: &dyn ActiveEventLoop, cause: StartCause) {
        self.inner.new_events(event_loop, cause);
    }

    fn window_event(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        #[cfg(feature = "devtools")]
        if self.handle_devtools_shortcut(window_id, &event) {
            return;
        }
        if self.handle_history_input(&event) {
            return;
        }
        // The app's close handlers may hold the window open (to save first).
        if matches!(event, WindowEvent::CloseRequested) && self.close_handlers.handle() {
            self.poll_windows();
            return;
        }
        self.event_handlers
            .apply_event(window_id, &event, event_loop);
        let theme_changed = matches!(event, WindowEvent::ThemeChanged(_));
        // Windows reports a minimized window as a zero-sized surface.
        let minimized = match &event {
            WindowEvent::SurfaceResized(size) => Some(size.width == 0 || size.height == 0),
            _ => None,
        };
        let occluded = match &event {
            WindowEvent::Occluded(occluded) => Some(*occluded),
            _ => None,
        };
        self.inner.window_event(event_loop, window_id, event);
        if let Some(window) = self.inner.windows.get_mut(&window_id) {
            if theme_changed {
                sync_color_scheme(window);
            }
            if let Some(minimized) = minimized {
                sync_visibility(window, |hidden| hidden.minimized = minimized);
            }
            if let Some(occluded) = occluded {
                sync_visibility(window, |hidden| hidden.occluded = occluded);
            }
        }
    }

    fn proxy_wake_up(&mut self, event_loop: &dyn ActiveEventLoop) {
        while let Ok(event) = self.inner.event_queue.try_recv() {
            match event {
                BlitzShellEvent::Embedder(event) => {
                    if let Some(event) = event.downcast_ref::<DioxusNativeEvent>() {
                        self.handle_dioxus_native_event(event_loop, event);
                    }
                }
                // The app's Back handlers see the system's Back before the page.
                #[cfg(target_os = "android")]
                BlitzShellEvent::Android(blitz_shell::AndroidEvent::Back)
                    if self.back_handlers.handle() =>
                {
                    self.poll_windows();
                }
                event => self.inner.handle_blitz_shell_event(event_loop, event),
            }
        }
    }
}

impl DioxusNativeApplication {
    /// Back and Forward as keys (Android without the back callback, a
    /// keyboard's Back and Forward keys) or as a mouse's side buttons: the
    /// app's handlers see each press before the page. Whether it was taken,
    /// its release with it.
    fn handle_history_input(&mut self, event: &WindowEvent) -> bool {
        use winit::event::{ButtonSource, ElementState, MouseButton};
        use winit::keyboard::{Key, NamedKey};
        let (input, pressed, repeat) = match event {
            WindowEvent::KeyboardInput { event: key, .. } => {
                let input = match key.logical_key {
                    Key::Named(NamedKey::BrowserBack) => HistoryInput::BackKey,
                    Key::Named(NamedKey::BrowserForward) => HistoryInput::ForwardKey,
                    _ => return false,
                };
                (input, key.state == ElementState::Pressed, key.repeat)
            }
            WindowEvent::PointerButton {
                button: ButtonSource::Mouse(button),
                state,
                ..
            } => {
                let input = match button {
                    MouseButton::Back => HistoryInput::BackButton,
                    MouseButton::Forward => HistoryInput::ForwardButton,
                    _ => return false,
                };
                (input, *state == ElementState::Pressed, false)
            }
            _ => return false,
        };
        let taken = self.history_taken.get(input);
        if !pressed {
            self.history_taken.set(input, false);
            return taken;
        }
        if repeat {
            return taken;
        }
        let taken = match input {
            HistoryInput::BackKey | HistoryInput::BackButton => self.back_handlers.handle(),
            HistoryInput::ForwardKey | HistoryInput::ForwardButton => {
                self.forward_handlers.handle()
            }
        };
        self.history_taken.set(input, taken);
        if taken {
            self.poll_windows();
        }
        taken
    }

    /// Let every window's document take up what a handler did.
    fn poll_windows(&mut self) {
        for window in self.inner.windows.values_mut() {
            window.poll();
            window.request_redraw();
        }
    }

    /// Every window's page is hidden while the app is suspended.
    fn set_suspended(&mut self, suspended: bool) {
        for window in self.inner.windows.values_mut() {
            sync_visibility(window, |hidden| hidden.suspended = suspended);
        }
    }
}

/// A Back or Forward key, or a mouse's side button.
#[derive(Clone, Copy)]
enum HistoryInput {
    BackKey,
    ForwardKey,
    BackButton,
    ForwardButton,
}

/// One flag for each [`HistoryInput`].
#[derive(Default)]
struct HistoryInputs([bool; 4]);

impl HistoryInputs {
    fn get(&self, input: HistoryInput) -> bool {
        self.0[input as usize]
    }

    fn set(&mut self, input: HistoryInput, taken: bool) {
        self.0[input as usize] = taken;
    }
}

/// Update the window's visibility signal (see [`crate::use_page_visible`]).
fn sync_visibility(
    window: &mut View<DioxusNativeWindowRenderer>,
    change: impl FnOnce(&mut Hidden),
) {
    let doc = window.downcast_doc_mut::<DioxusDocument>();
    let mut changed = false;
    doc.vdom.in_scope(ScopeId::ROOT, || {
        if let Some(context) = try_consume_context::<WindowVisibility>() {
            context.update(change);
            changed = true;
        }
    });
    if changed {
        window.poll();
    }
}

/// Update the window's color scheme signal from the scheme Blitz renders with
fn sync_color_scheme(window: &mut View<DioxusNativeWindowRenderer>) {
    let scheme = ColorScheme::from(window.current_theme());
    let doc = window.downcast_doc_mut::<DioxusDocument>();
    doc.vdom.in_scope(ScopeId::ROOT, || {
        if let Some(context) = try_consume_context::<WindowColorScheme>() {
            context.update(scheme);
        }
    });
    window.poll();
    window.request_redraw();
}
