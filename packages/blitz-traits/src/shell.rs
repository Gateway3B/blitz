//! Abstraction over windowing / operating system ("shell") functionality

use cursor_icon::CursorIcon;

/// Type representing an error performing a clipboard operation
// TODO: fill out with meaningful errors
pub struct ClipboardError;

/// What a focused text field is for: its `inputmode`, or else what its `type`
/// implies, as browsers choose the on-screen keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextInputKind {
    /// Ordinary text.
    #[default]
    Text,
    /// A search query (the keyboard's action key searches).
    Search,
    /// An email address.
    Email,
    /// A URL.
    Url,
    /// A telephone number.
    Tel,
    /// Whole numbers (`inputmode="numeric"`).
    Numeric,
    /// Numbers with a decimal separator and a sign (`type="number"`,
    /// `inputmode="decimal"`).
    Decimal,
    /// A password: hidden, with no suggestions and nothing learnt.
    Password,
    /// Several lines of text (`<textarea>`).
    Multiline,
    /// No on-screen keyboard (`inputmode="none"`): the page provides its own.
    None,
}

impl TextInputKind {
    /// The kind for a text field with this `inputmode` attribute (if any),
    /// `type` attribute (for an `<input>`), or neither (a `<textarea>`).
    pub fn of(inputmode: Option<&str>, input_type: Option<&str>, is_textarea: bool) -> Self {
        let by_mode = match inputmode.map(str::to_ascii_lowercase).as_deref() {
            Some("none") => Some(Self::None),
            Some("text") => Some(Self::Text),
            Some("search") => Some(Self::Search),
            Some("email") => Some(Self::Email),
            Some("url") => Some(Self::Url),
            Some("tel") => Some(Self::Tel),
            Some("numeric") => Some(Self::Numeric),
            Some("decimal") => Some(Self::Decimal),
            _ => None,
        };
        // A password stays hidden whatever its mode asks for.
        let input_type = input_type.map(str::to_ascii_lowercase);
        if input_type.as_deref() == Some("password") {
            return Self::Password;
        }
        if let Some(kind) = by_mode {
            return kind;
        }
        if is_textarea {
            return Self::Multiline;
        }
        match input_type.as_deref() {
            Some("search") => Self::Search,
            Some("email") => Self::Email,
            Some("url") => Self::Url,
            Some("tel") => Self::Tel,
            Some("number") => Self::Decimal,
            _ => Self::Text,
        }
    }
}

/// Abstraction over windowing / operating system ("shell") functionality that allows a Blitz document
/// to access that functionality without depending on a specific shell environment.
pub trait ShellProvider: Send + Sync + 'static {
    fn request_redraw(&self) {}
    /// Request a redraw once `delay` has passed: for a document that waits on time with
    /// nothing to draw meanwhile (a touch's press shown after the tap timeout), so that it
    /// does not draw empty frames until then. The default redraws at once.
    fn request_redraw_after(&self, delay: std::time::Duration) {
        let _ = delay;
        self.request_redraw();
    }
    fn set_cursor(&self, icon: Option<CursorIcon>) {
        let _ = icon;
    }
    fn set_window_title(&self, title: String) {
        let _ = title;
    }
    fn set_ime_enabled(&self, is_enabled: bool) {
        let _ = is_enabled;
    }
    /// What the text field taking focus is for, so that the shell can show the
    /// on-screen keyboard that suits it. Called before `set_ime_enabled(true)`.
    fn set_text_input_kind(&self, kind: TextInputKind) {
        let _ = kind;
    }
    fn set_ime_cursor_area(&self, x: f32, y: f32, width: f32, height: f32) {
        let _ = x;
        let _ = y;
        let _ = width;
        let _ = height;
    }
    /// Request clipboard text, delivered asynchronously to the document as a `UiEvent`.
    /// The text is applied to whichever text input is focused when it arrives.
    fn request_clipboard_text(&self) -> Result<(), ClipboardError> {
        Err(ClipboardError)
    }
    fn set_clipboard_text(&self, text: String) -> Result<(), ClipboardError> {
        let _ = text;
        Err(ClipboardError)
    }
    fn open_file_dialog(
        &self,
        multiple: bool,
        filter: Option<FileDialogFilter>,
    ) -> Vec<std::path::PathBuf> {
        let _ = multiple;
        let _ = filter;
        vec![]
    }

    /// The system's Back (Android's back button or gesture) went unhandled: the page did
    /// not handle it and had no popover for it to close. Leave the app as the platform
    /// does: Android puts it in the background.
    fn leave_on_back(&self) {}

    // Window chrome controls, for documents that draw their own titlebar
    // (e.g. a frameless window with an HTML titlebar).
    fn request_window_close(&self) {}
    fn set_window_minimized(&self, minimized: bool) {
        let _ = minimized;
    }
    fn set_window_maximized(&self, maximized: bool) {
        let _ = maximized;
    }
    fn is_window_maximized(&self) -> bool {
        false
    }
    fn set_window_decorations(&self, decorations: bool) {
        let _ = decorations;
    }
    /// Begin an interactive user-driven move of the window (call from a
    /// mousedown handler on a drag region)
    fn drag_window(&self) {}

    /// Open developer tools inspecting the document with the given id
    fn open_devtools(&self, doc_id: usize) {
        let _ = doc_id;
    }
}

pub struct DummyShellProvider;
impl ShellProvider for DummyShellProvider {}

/// The system color scheme (light and dark mode)
#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub enum ColorScheme {
    #[default]
    Light,
    Dark,
}

/// How far something reaches in from each edge of the viewport, in physical
/// pixels.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Insets {
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub left: u32,
}

impl Insets {
    pub const ZERO: Self = Self {
        top: 0,
        right: 0,
        bottom: 0,
        left: 0,
    };

    pub fn new(top: u32, right: u32, bottom: u32, left: u32) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Viewport {
    pub color_scheme: ColorScheme,
    pub window_size: (u32, u32),
    pub hidpi_scale: f32,
    pub zoom: f32,
    /// How far the system's bars, cutouts and rounded corners reach into the
    /// viewport: what `env(safe-area-inset-*)` reports. Zero where the shell
    /// keeps the viewport clear of them instead (see
    /// [`ViewportFit`]).
    pub safe_area_insets: Insets,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            window_size: (0, 0),
            hidpi_scale: 1.0,
            zoom: 1.0,
            color_scheme: ColorScheme::Light,
            safe_area_insets: Insets::ZERO,
        }
    }
}

/// Whether a page fills the screen under the system's bars and cutouts and
/// keeps its content clear of them with `env(safe-area-inset-*)` (`Cover`), or
/// the shell keeps the whole viewport clear of them (`Auto`). A page asks for
/// `Cover` as it does in a browser: `<meta name="viewport"
/// content="viewport-fit=cover">`.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewportFit {
    #[default]
    Auto,
    Cover,
}

impl ViewportFit {
    /// The `viewport-fit` of a viewport `<meta>` element's `content`.
    pub fn from_meta_content(content: &str) -> Self {
        let cover = content.split([',', ';']).any(|item| {
            let mut parts = item.splitn(2, '=');
            let key = parts.next().unwrap_or("").trim();
            let value = parts.next().unwrap_or("").trim();
            key.eq_ignore_ascii_case("viewport-fit") && value.eq_ignore_ascii_case("cover")
        });
        if cover { Self::Cover } else { Self::Auto }
    }
}

impl Viewport {
    pub fn new(
        physical_width: u32,
        physical_height: u32,
        scale_factor: f32,
        color_scheme: ColorScheme,
    ) -> Self {
        Self {
            window_size: (physical_width, physical_height),
            hidpi_scale: scale_factor,
            zoom: 1.0,
            color_scheme,
            safe_area_insets: Insets::ZERO,
        }
    }

    /// Total scaling, computed as `hidpi_scale_factor * zoom`
    pub fn scale(&self) -> f32 {
        self.hidpi_scale * self.zoom
    }
    /// Same as [`scale`](Self::scale) but `f64` instead of `f32`
    pub fn scale_f64(&self) -> f64 {
        self.scale() as f64
    }

    /// The viewport size in CSS pixels (physical window size divided by the
    /// total scale factor)
    pub fn logical_size(&self) -> (f32, f32) {
        let scale = self.scale();
        (
            self.window_size.0 as f32 / scale,
            self.window_size.1 as f32 / scale,
        )
    }

    /// Set hidpi scale factor
    pub fn set_hidpi_scale(&mut self, scale: f32) {
        self.hidpi_scale = scale;
    }

    /// Get document zoom level
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Set document zoom level (`1.0` is unzoomed)
    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom;
    }

    pub fn zoom_by(&mut self, zoom: f32) {
        self.zoom += zoom;
    }

    pub fn zoom_mut(&mut self) -> &mut f32 {
        &mut self.zoom
    }
}

/// Filter provided by the dom for an file picker
pub struct FileDialogFilter {
    pub name: String,
    pub extensions: Vec<String>,
}
