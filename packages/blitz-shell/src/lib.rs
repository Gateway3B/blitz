#![cfg_attr(docsrs, feature(doc_cfg))]

//! Event loop, windowing and system integration.
//!
//! ## Feature flags
//!  - `default`: Enables the features listed below.
//!  - `accessibility`: Enables [`accesskit`] accessibility support.
//!  - `hot-reload`: Enables hot-reloading of Dioxus RSX.
//!  - `tracing`: Enables tracing support.

#[cfg(target_os = "android")]
mod android;
mod application;
mod convert_events;
mod dnd;
mod event;
mod net;
mod window;

#[cfg(feature = "accessibility")]
mod accessibility;
#[cfg(feature = "devtools")]
mod devtools;
#[cfg(all(feature = "media", not(target_arch = "wasm32")))]
mod media;

#[cfg(target_os = "android")]
pub use crate::android::{AndroidEvent, keyboard_inset};
pub use crate::application::BlitzApplication;
pub use crate::event::{BlitzShellEvent, BlitzShellProxy};
#[cfg(all(feature = "media", not(target_arch = "wasm32")))]
pub use crate::media::RodioMediaProvider;
pub use crate::window::{View, WindowConfig};

#[cfg(feature = "data-uri")]
pub use crate::net::DataUriNetProvider;

#[cfg(all(
    feature = "file-dialog",
    any(
        target_os = "windows",
        target_os = "macos",
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    )
))]
use blitz_traits::shell::FileDialogFilter;
use blitz_traits::shell::{ShellProvider, TextInputKind};
use std::sync::Arc;
use winit::cursor::{Cursor, CursorIcon};
use winit::dpi::{LogicalPosition, LogicalSize};
pub use winit::event_loop::{ControlFlow, EventLoop, EventLoopProxy};
pub use winit::window::Window;
use winit::window::{
    ImeCapabilities, ImeEnableRequest, ImeHint, ImePurpose, ImeRequest, ImeRequestData,
};

#[derive(Default)]
pub struct Config {
    pub stylesheets: Vec<String>,
    pub base_url: Option<String>,
}

/// Build an event loop for the application
pub fn create_default_event_loop() -> EventLoop {
    let mut ev_builder = EventLoop::builder();
    #[cfg(target_os = "android")]
    {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        ev_builder.with_android_app(current_android_app());
    }

    let event_loop = ev_builder.build().unwrap();
    event_loop.set_control_flow(ControlFlow::Wait);

    event_loop
}

#[cfg(target_os = "android")]
static ANDROID_APP: std::sync::OnceLock<android_activity::AndroidApp> = std::sync::OnceLock::new();

#[cfg(target_os = "android")]
#[cfg_attr(docsrs, doc(cfg(target_os = "android")))]
/// Set the current [`AndroidApp`](android_activity::AndroidApp).
pub fn set_android_app(app: android_activity::AndroidApp) {
    // Android may start a second Activity in a process whose first one already ran,
    // calling `android_main` again. winit builds one event loop per process, so that run
    // cannot start: end the process, and Android starts a fresh one for the Activity,
    // rather than crashing on every launch.
    if ANDROID_APP.set(app).is_err() {
        std::process::exit(0);
    }
}

#[cfg(target_os = "android")]
#[cfg_attr(docsrs, doc(cfg(target_os = "android")))]
/// Get the current [`AndroidApp`](android_activity::AndroidApp).
/// This will panic if the android activity has not been setup with [`set_android_app`].
pub fn current_android_app() -> android_activity::AndroidApp {
    ANDROID_APP.get().unwrap().clone()
}

#[cfg(target_os = "android")]
#[cfg_attr(docsrs, doc(cfg(target_os = "android")))]
/// The app's private files directory, once [`set_android_app`] has run.
pub fn android_data_dir() -> Option<std::path::PathBuf> {
    ANDROID_APP.get()?.internal_data_path()
}

pub struct BlitzShellProvider {
    window: Arc<dyn Window>,
    proxy: BlitzShellProxy,
    doc_id: usize,
    /// What the focused text field is for (see `set_text_input_kind`).
    text_input_kind: std::sync::Mutex<TextInputKind>,
}
impl BlitzShellProvider {
    pub fn new(window: Arc<dyn Window>, proxy: BlitzShellProxy, doc_id: usize) -> Self {
        Self {
            window,
            proxy,
            doc_id,
            text_input_kind: Default::default(),
        }
    }
}

/// The IME's hint and purpose for a kind of text field.
fn ime_hint_and_purpose(kind: TextInputKind) -> (ImeHint, ImePurpose) {
    match kind {
        TextInputKind::Text | TextInputKind::Search | TextInputKind::None => (
            ImeHint::COMPLETION | ImeHint::SPELLCHECK,
            ImePurpose::Normal,
        ),
        TextInputKind::Multiline => (
            ImeHint::COMPLETION | ImeHint::SPELLCHECK | ImeHint::MULTILINE,
            ImePurpose::Normal,
        ),
        TextInputKind::Email => (ImeHint::LATIN, ImePurpose::Email),
        TextInputKind::Url => (ImeHint::LATIN, ImePurpose::Url),
        TextInputKind::Tel => (ImeHint::NONE, ImePurpose::Phone),
        TextInputKind::Numeric | TextInputKind::Decimal => (ImeHint::NONE, ImePurpose::Number),
        TextInputKind::Password => (
            ImeHint::HIDDEN_TEXT | ImeHint::SENSITIVE_DATA,
            ImePurpose::Password,
        ),
    }
}

impl ShellProvider for BlitzShellProvider {
    fn request_redraw(&self) {
        self.proxy.send_event(BlitzShellEvent::RequestRedraw {
            doc_id: self.doc_id,
        });
    }
    fn request_redraw_after(&self, delay: std::time::Duration) {
        let proxy = self.proxy.clone();
        let doc_id = self.doc_id;
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            proxy.send_event(BlitzShellEvent::RequestRedraw { doc_id });
        });
    }
    fn set_cursor(&self, icon: Option<CursorIcon>) {
        match icon {
            Some(icon) => {
                self.window.set_cursor_visible(true);
                self.window.set_cursor(Cursor::Icon(icon));
            }
            None => {
                self.window.set_cursor(Cursor::Icon(CursorIcon::Default));
                self.window.set_cursor_visible(false)
            }
        }
    }
    fn set_window_title(&self, title: String) {
        self.window.set_title(&title);
    }
    fn set_text_input_kind(&self, kind: TextInputKind) {
        *self.text_input_kind.lock().unwrap() = kind;
    }
    fn set_ime_enabled(&self, is_enabled: bool) {
        let kind = *self.text_input_kind.lock().unwrap();
        #[cfg(target_os = "android")]
        if crate::android::set_keyboard_visible(is_enabled, kind) {
            return;
        }
        if is_enabled {
            let (hint, purpose) = ime_hint_and_purpose(kind);
            let request = ImeEnableRequest::new(
                ImeCapabilities::new().with_hint_and_purpose(),
                ImeRequestData::default().with_hint_and_purpose(hint, purpose),
            )
            // A backend that refuses the hint still gets a plain request.
            .or_else(|| ImeEnableRequest::new(ImeCapabilities::new(), ImeRequestData::default()));
            if let Some(request) = request {
                let _ = self.window.request_ime_update(ImeRequest::Enable(request));
            }
        } else {
            let _ = self.window.request_ime_update(ImeRequest::Disable);
        }
    }
    fn set_ime_cursor_area(&self, x: f32, y: f32, width: f32, height: f32) {
        let _ = self.window.request_ime_update(ImeRequest::Update(
            ImeRequestData::default().with_cursor_area(
                LogicalPosition::new(x, y).into(),
                LogicalSize::new(width, height).into(),
            ),
        ));
    }

    fn leave_on_back(&self) {
        #[cfg(target_os = "android")]
        crate::android::leave();
    }

    fn request_window_close(&self) {
        self.proxy.send_event(BlitzShellEvent::CloseWindow {
            window_id: self.window.id(),
        });
    }
    fn set_window_minimized(&self, minimized: bool) {
        self.window.set_minimized(minimized);
    }
    fn set_window_maximized(&self, maximized: bool) {
        self.window.set_maximized(maximized);
    }
    fn is_window_maximized(&self) -> bool {
        self.window.is_maximized()
    }
    fn set_window_decorations(&self, decorations: bool) {
        self.window.set_decorations(decorations);
    }
    fn drag_window(&self) {
        let _ = self.window.drag_window();
    }

    #[cfg(feature = "devtools")]
    fn open_devtools(&self, doc_id: usize) {
        self.proxy
            .send_event(BlitzShellEvent::OpenDevtools { doc_id });
    }

    fn request_clipboard_text(&self) -> Result<(), blitz_traits::shell::ClipboardError> {
        self.proxy
            .send_event(BlitzShellEvent::RequestClipboardText {
                window_id: self.window.id(),
            });
        Ok(())
    }

    fn set_clipboard_text(&self, text: String) -> Result<(), blitz_traits::shell::ClipboardError> {
        self.proxy
            .send_event(BlitzShellEvent::SetClipboardText { text });
        Ok(())
    }

    #[cfg(all(
        feature = "file-dialog",
        any(
            target_os = "windows",
            target_os = "macos",
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        )
    ))]
    fn open_file_dialog(
        &self,
        multiple: bool,
        filter: Option<FileDialogFilter>,
    ) -> Vec<std::path::PathBuf> {
        let mut dialog = rfd::FileDialog::new();
        if let Some(FileDialogFilter { name, extensions }) = filter {
            dialog = dialog.add_filter(&name, &extensions);
        }
        let files = if multiple {
            dialog.pick_files()
        } else {
            dialog.pick_file().map(|file| vec![file])
        };
        files.unwrap_or_default()
    }
}
