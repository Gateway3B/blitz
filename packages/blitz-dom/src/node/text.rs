use blitz_traits::{
    events::{BlitzImeEvent, BlitzKeyEvent},
    shell::ShellProvider,
};
use keyboard_types::{Key, Modifiers, NamedKey};
use parley::{FontContext, LayoutContext, PlainEditorDriver};
use std::num::NonZeroUsize;
use std::ops::{Deref, DerefMut};

use crate::text::parley::TextBrush;
use crate::util::ACTION_MOD;

// TODO: support keypress events
pub enum GeneratedTextInputEvent {
    Input,
    Select,
    PreEditChange,
    Submit,
}

/// The character a password input shows in place of each character of its value.
pub const PASSWORD_MASK: char = '\u{2022}';

/// `text` with every character replaced by [`PASSWORD_MASK`].
fn mask(text: &str) -> String {
    text.chars().map(|_| PASSWORD_MASK).collect()
}

/// The byte offset of the `index`th character of `text`, or its length if it is shorter.
fn char_to_byte(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(i, _)| i)
}

/// How many characters of `text` come before the byte offset `byte`.
fn byte_to_char(text: &str, byte: usize) -> usize {
    text.char_indices().take_while(|(i, _)| *i < byte).count()
}

pub struct TextInputData {
    /// A parley TextEditor instance.
    ///
    /// For a password input this holds one [`PASSWORD_MASK`] per character of the value rather
    /// than the value itself, so read the value with [`value`](Self::value) and change it with
    /// [`set_text`](Self::set_text) rather than through the editor.
    pub editor: Box<parley::PlainEditor<TextBrush>>,
    /// The value of a password input. Keeping it out of the editor means that layout, painting,
    /// hit testing and the clipboard only ever see the mask.
    secret: Option<String>,
    wrap_width: Option<f32>,
    /// Whether the input is a singleline or multiline input
    pub is_multiline: bool,
    /// The scroll offset of the text content within the input, in CSS (unscaled) pixels.
    ///
    /// For single-line inputs this is a horizontal offset; for multi-line inputs it is a
    /// vertical offset. It is kept up to date so that the caret remains visible within the
    /// input's content box.
    pub scroll_offset: f32,
    /// Offset (in physical CSS px) of the unrounded content box origin from the rounded one in
    /// `final_layout`. Paint draws text from the unrounded origin so that it keeps its sub-pixel
    /// position while box edges stay snapped. Set by the `writing-mode` layout pass; zero otherwise.
    pub content_box_subpixel_offset: taffy::Point<f32>,
    /// The `placeholder` attribute laid out in the `::placeholder` style. It is painted while
    /// the control has no text in it, and is never masked.
    pub placeholder: Option<Box<PlaceholderText>>,
}

/// A text control's placeholder: its text, laid out, and the colour it is painted in.
#[derive(Clone)]
pub struct PlaceholderText {
    pub layout: parley::Layout<TextBrush>,
    /// The `color` of the control's `::placeholder` style.
    pub color: style::color::AbsoluteColor,
    text: String,
    style: parley::TextStyle<'static, 'static, TextBrush>,
    alignment: parley::Alignment,
}

impl PlaceholderText {
    pub(crate) fn new(
        text: String,
        style: parley::TextStyle<'static, 'static, TextBrush>,
        alignment: parley::Alignment,
        color: style::color::AbsoluteColor,
    ) -> Self {
        Self {
            layout: parley::Layout::new(),
            color,
            text,
            style,
            alignment,
        }
    }

    /// The placeholder's text. A single-line control's has no line breaks in it.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Shapes the text and breaks it at `wrap_width` device pixels (`None` for a single line).
    fn relayout(
        &mut self,
        font_ctx: &mut FontContext,
        layout_ctx: &mut LayoutContext<TextBrush>,
        scale: f32,
        wrap_width: Option<f32>,
    ) {
        let mut builder = layout_ctx.tree_builder(font_ctx, scale, true, &self.style);
        builder.push_text(&self.text);
        builder.build_into(&mut self.layout);
        self.layout
            .set_alignment(self.alignment, parley::AlignmentOptions::default());
        self.layout.break_all_lines(wrap_width);
    }
}

// FIXME: Implement Clone for PlainEditor
impl Clone for TextInputData {
    fn clone(&self) -> Self {
        TextInputData::new(self.is_multiline, self.is_password())
    }
}

impl TextInputData {
    pub fn new(is_multiline: bool, is_password: bool) -> Self {
        let editor = Box::new(parley::PlainEditor::new(16.0));
        Self {
            editor,
            secret: is_password.then(String::new),
            wrap_width: None,
            is_multiline,
            scroll_offset: 0.0,
            content_box_subpixel_offset: taffy::Point::ZERO,
            placeholder: None,
        }
    }

    /// The placeholder, if it is showing: the control has one and has no text in it, not even
    /// text that an input method is composing.
    pub fn shown_placeholder(&self) -> Option<&PlaceholderText> {
        self.placeholder
            .as_deref()
            .filter(|_| self.editor.raw_text().is_empty())
    }

    /// Lays the placeholder out again, as after the fonts, the scale or the wrap width changed.
    pub(crate) fn relayout_placeholder(
        &mut self,
        font_ctx: &mut FontContext,
        layout_ctx: &mut LayoutContext<TextBrush>,
    ) {
        let scale = self.editor.get_scale();
        let wrap_width = self.wrap_width.map(|width| width * scale);
        if let Some(placeholder) = self.placeholder.as_deref_mut() {
            placeholder.relayout(font_ctx, layout_ctx, scale, wrap_width);
        }
    }

    /// Returns the CSS-pixel offset that centers the placeholder of a single-line control in
    /// the content box. It is that of the text unless `::placeholder` changes the font.
    pub fn placeholder_centering_offset(&self, content_box_height: f32) -> f32 {
        match self.placeholder.as_deref() {
            Some(placeholder) if !self.is_multiline => {
                let layout = &placeholder.layout;
                ((content_box_height - layout.height() / layout.scale()) / 2.0).max(0.0)
            }
            _ => 0.0,
        }
    }

    pub(crate) fn set_scale(&mut self, scale: f32) {
        self.editor.set_scale(scale);
        if let Some(width) = self.wrap_width {
            self.editor.set_width(Some(width * scale));
        }
    }

    /// Sets the editor's wrap width in CSS pixels.
    pub(crate) fn set_wrap_width(&mut self, width: Option<f32>) {
        self.wrap_width = width;
        self.editor
            .set_width(width.map(|width| width * self.editor.get_scale()));
    }

    /// Returns the CSS-pixel offset that centers a single line in the content box.
    pub(crate) fn vertical_centering_offset(&self, content_box_height: f32) -> f32 {
        if self.is_multiline {
            return 0.0;
        }
        self.editor.try_layout().map_or(0.0, |layout| {
            ((content_box_height - layout.height() / layout.scale()) / 2.0).max(0.0)
        })
    }

    /// The baseline of the first line, from the top of the text, and the height of the text, in
    /// CSS pixels, if the editor's layout is up to date.
    pub(crate) fn first_baseline_and_height(&self) -> Option<(f32, f32)> {
        let layout = self.editor.try_layout()?;
        let line = layout.lines().next()?;
        let scale = layout.scale();
        Some((line.metrics().baseline / scale, layout.height() / scale))
    }

    /// The height of the first line box in CSS pixels, if the editor's layout is up to date.
    pub(crate) fn first_line_height(&self) -> Option<f32> {
        let layout = self.editor.try_layout()?;
        let line = layout.lines().next()?;
        Some(line.metrics().line_height / layout.scale())
    }

    /// Handles a click at a CSS-pixel point relative to the scrolled text origin.
    pub(crate) fn click_at_point(
        &mut self,
        font_ctx: &mut FontContext,
        layout_ctx: &mut LayoutContext<TextBrush>,
        point: taffy::Point<f32>,
        click_count: u16,
        shift: bool,
    ) {
        let scale = self.editor.get_scale();
        let (x, y) = (point.x * scale, point.y * scale);
        let is_password = self.is_password();
        let mut driver = self.editor.driver(font_ctx, layout_ctx);
        match click_count {
            1 if shift => driver.shift_click_extension(x, y),
            1 => driver.move_to_point(x, y),
            // A mask has no words in it to select.
            2 if is_password => driver.select_all(),
            2 => driver.select_word_at_point(x, y),
            _ => driver.select_hard_line_at_point(x, y),
        }
    }

    /// Extends a drag selection to a CSS-pixel point relative to the scrolled text origin.
    pub(crate) fn extend_selection_to_point(
        &mut self,
        font_ctx: &mut FontContext,
        layout_ctx: &mut LayoutContext<TextBrush>,
        point: taffy::Point<f32>,
    ) {
        let scale = self.editor.get_scale();
        self.editor
            .driver(font_ctx, layout_ctx)
            .extend_selection_to_point(point.x * scale, point.y * scale);
    }

    /// Whether this is a password input, whose value is shown as [`PASSWORD_MASK`]s.
    pub fn is_password(&self) -> bool {
        self.secret.is_some()
    }

    /// The control's value, without any text that an input method is still composing.
    pub fn value(&self) -> String {
        match &self.secret {
            Some(secret) => secret.clone(),
            None => self.editor.text().to_string(),
        }
    }

    /// The control's value including any text that an input method is composing in it. The
    /// composing text of a password input is never kept, so there it is the same as
    /// [`value`](Self::value).
    pub fn raw_value(&self) -> String {
        match &self.secret {
            Some(secret) => secret.clone(),
            None => self.editor.raw_text().to_string(),
        }
    }

    /// Replaces the value without laying the text out again.
    pub(crate) fn replace_text(&mut self, text: &str) {
        match &mut self.secret {
            Some(secret) => {
                text.clone_into(secret);
                self.editor.set_text(&mask(text));
            }
            None => self.editor.set_text(text),
        }
    }

    pub fn set_text(
        &mut self,
        font_ctx: &mut FontContext,
        layout_ctx: &mut LayoutContext<TextBrush>,
        text: &str,
    ) {
        let unchanged = match &self.secret {
            Some(secret) => secret == text,
            None => self.editor.text() == text,
        };
        if !unchanged {
            self.replace_text(text);
            self.editor.driver(font_ctx, layout_ctx).refresh_layout();
        }
    }

    /// Switches between showing the value and masking it, as when an `<input>`'s `type` changes
    /// to or from `password`. The value and the selection are kept.
    pub(crate) fn set_password(
        &mut self,
        font_ctx: &mut FontContext,
        layout_ctx: &mut LayoutContext<TextBrush>,
        is_password: bool,
    ) {
        if is_password == self.is_password() {
            return;
        }
        let mut driver = self.editor.driver(font_ctx, layout_ctx);
        driver.clear_compose();
        let shown = driver.editor.raw_text();
        let selection = driver.editor.raw_selection();
        let anchor = byte_to_char(shown, selection.anchor().index());
        let focus = byte_to_char(shown, selection.focus().index());
        let shown = match self.secret.take() {
            Some(secret) => secret,
            None => {
                let masked = mask(shown);
                self.secret = Some(shown.to_string());
                masked
            }
        };
        driver.editor.set_text(&shown);
        driver.select_byte_range(char_to_byte(&shown, anchor), char_to_byte(&shown, focus));
    }

    /// A driver for the editor that keeps a password input's value in step with its mask.
    fn driver<'a>(
        &'a mut self,
        font_ctx: &'a mut FontContext,
        layout_ctx: &'a mut LayoutContext<TextBrush>,
    ) -> EditDriver<'a> {
        EditDriver {
            driver: self.editor.driver(font_ctx, layout_ctx),
            secret: self.secret.as_mut(),
        }
    }

    /// The laid-out text size in CSS pixels, if the editor's layout is up to date.
    pub fn metrics(&self) -> Option<taffy::Size<f32>> {
        let layout = self.editor.try_layout()?;
        // Trailing spaces hang beyond wrapped lines, but on a single line the
        // caret can sit after them and the input needs to scroll that far.
        let width = if self.is_multiline {
            layout.width()
        } else {
            layout.full_width()
        };
        Some(taffy::Size {
            width: width / layout.scale(),
            height: layout.height() / layout.scale(),
        })
    }

    /// Recompute [`Self::scroll_offset`] so that the caret stays visible within the input's
    /// content box.
    ///
    /// `content_box_width` and `content_box_height` are the dimensions of the input's content
    /// box in CSS (unscaled) pixels.
    pub fn clamp_scroll_offset(&mut self, content_box_width: f32, content_box_height: f32) {
        let Some(size) = self.metrics() else {
            return;
        };
        // Convert the caret from device pixels to CSS pixels to match the text size.
        let scale = self.editor.get_scale();

        // The caret geometry relative to the start of the text content.
        let Some(caret) = self.editor.cursor_geometry(1.5) else {
            return;
        };

        // Caret bounds and content/viewport extents along the scrolling axis (CSS pixels).
        let (caret_start, caret_end, content, viewport) = if self.is_multiline {
            (
                caret.y0 as f32 / scale,
                caret.y1 as f32 / scale,
                size.height,
                content_box_height,
            )
        } else {
            (
                caret.x0 as f32 / scale,
                caret.x1 as f32 / scale,
                size.width,
                content_box_width,
            )
        };

        let mut offset = self.scroll_offset;

        // Scroll so that both edges of the caret are within the visible region.
        if caret_end > offset + viewport {
            offset = caret_end - viewport;
        }
        if caret_start < offset {
            offset = caret_start;
        }

        // Never scroll past the content, and never scroll into negative space. The content
        // extent includes the caret so that a caret at the very end remains fully visible
        // (its rendered width extends slightly past the text).
        let max_offset = (content.max(caret_end) - viewport).max(0.0);
        self.scroll_offset = offset.clamp(0.0, max_offset);
    }

    /// The maximum valid value of [`Self::scroll_offset`] (in CSS pixels) given the input's
    /// content box, i.e. the extent by which the text content overflows the content box along
    /// the input's scroll axis.
    ///
    /// `content_box_width` and `content_box_height` are the dimensions of the input's content
    /// box in CSS (unscaled) pixels.
    pub fn max_scroll_offset(&self, content_box_width: f32, content_box_height: f32) -> f32 {
        let Some(size) = self.metrics() else {
            return 0.0;
        };
        let (content, viewport) = if self.is_multiline {
            (size.height, content_box_height)
        } else {
            (size.width, content_box_width)
        };
        (content - viewport).max(0.0)
    }

    /// Scroll the input's text content by `delta` CSS pixels along its scroll axis (horizontal
    /// for single-line inputs, vertical for multi-line inputs), clamping to the scrollable
    /// range.
    ///
    /// Returns the portion of `delta` that could not be consumed (because the input was already
    /// scrolled to its limit), so the caller can bubble it up to an ancestor scroller.
    pub fn scroll_by(
        &mut self,
        delta: f32,
        content_box_width: f32,
        content_box_height: f32,
    ) -> f32 {
        let max_offset = self.max_scroll_offset(content_box_width, content_box_height);
        if max_offset <= 0.0 {
            return delta;
        }

        // Match the sign convention used for block scrolling: a positive delta decreases the
        // scroll offset.
        let new_offset = (self.scroll_offset - delta).clamp(0.0, max_offset);
        let consumed = self.scroll_offset - new_offset;
        self.scroll_offset = new_offset;
        delta - consumed
    }

    pub(crate) fn apply_keypress_event(
        &mut self,
        font_ctx: &mut FontContext,
        layout_ctx: &mut LayoutContext<TextBrush>,
        shell_provider: &dyn ShellProvider,
        event: BlitzKeyEvent,
    ) -> Option<GeneratedTextInputEvent> {
        // Do nothing if it is a keyup event
        if !event.state.is_pressed() {
            return None;
        }

        let mods = event.modifiers;
        let shift = mods.contains(Modifiers::SHIFT);
        let action_mod = mods.contains(ACTION_MOD);

        let is_multiline = self.is_multiline;
        let mut driver = self.driver(font_ctx, layout_ctx);
        match event.key {
            Key::Character(c) if action_mod && matches!(c.as_str(), "c" | "x" | "v") => {
                match c.to_lowercase().as_str() {
                    // Copying leaves the value as it was: no `input` event.
                    "c" => {
                        if let Some(text) = driver.editor.selected_text() {
                            let _ = shell_provider.set_clipboard_text(text.to_owned());
                        }
                        return None;
                    }
                    // A cut is an edit only when it removed something.
                    "x" => {
                        let text = driver.editor.selected_text()?;
                        let _ = shell_provider.set_clipboard_text(text.to_owned());
                        driver.delete_selection()
                    }
                    "v" => {
                        let _ = shell_provider.request_clipboard_text();
                        return None;
                    }
                    _ => unreachable!(),
                }

                return Some(GeneratedTextInputEvent::Input);
            }
            Key::Character(c) if action_mod && matches!(c.to_lowercase().as_str(), "a") => {
                if shift {
                    driver.collapse_selection()
                } else {
                    driver.select_all()
                }
                return Some(GeneratedTextInputEvent::Select);
            }
            Key::Named(NamedKey::ArrowLeft) => {
                if action_mod {
                    if shift {
                        driver.select_word_left()
                    } else {
                        driver.move_word_left()
                    }
                } else if shift {
                    driver.select_left()
                } else {
                    driver.move_left()
                }
                return Some(GeneratedTextInputEvent::Select);
            }
            Key::Named(NamedKey::ArrowRight) => {
                if action_mod {
                    if shift {
                        driver.select_word_right()
                    } else {
                        driver.move_word_right()
                    }
                } else if shift {
                    driver.select_right()
                } else {
                    driver.move_right()
                }
                return Some(GeneratedTextInputEvent::Select);
            }
            Key::Named(NamedKey::ArrowUp) => {
                if shift {
                    driver.select_up()
                } else {
                    driver.move_up()
                }
                return Some(GeneratedTextInputEvent::Select);
            }
            Key::Named(NamedKey::ArrowDown) => {
                if shift {
                    driver.select_down()
                } else {
                    driver.move_down()
                }
                return Some(GeneratedTextInputEvent::Select);
            }
            Key::Named(NamedKey::Home) => {
                if action_mod {
                    if shift {
                        driver.select_to_text_start()
                    } else {
                        driver.move_to_text_start()
                    }
                } else if shift {
                    driver.select_to_line_start()
                } else {
                    driver.move_to_line_start()
                }
                return Some(GeneratedTextInputEvent::Select);
            }
            Key::Named(NamedKey::End) => {
                if action_mod {
                    if shift {
                        driver.select_to_text_end()
                    } else {
                        driver.move_to_text_end()
                    }
                } else if shift {
                    driver.select_to_line_end()
                } else {
                    driver.move_to_line_end()
                }
                return Some(GeneratedTextInputEvent::Select);
            }
            Key::Named(NamedKey::Delete) => {
                if action_mod {
                    driver.delete_word()
                } else {
                    driver.delete()
                }
                return Some(GeneratedTextInputEvent::Input);
            }

            // On macOS this is handled by the apple standard keybindings
            #[cfg(not(target_os = "macos"))]
            Key::Named(NamedKey::Backspace) => {
                if action_mod {
                    driver.backdelete_word()
                } else {
                    driver.backdelete()
                }
                return Some(GeneratedTextInputEvent::Input);
            }

            Key::Character(c) if c == "\n" => {
                if is_multiline {
                    driver.insert_or_replace_selection("\n");
                    return Some(GeneratedTextInputEvent::Input);
                } else {
                    return Some(GeneratedTextInputEvent::Submit);
                }
            }
            Key::Named(NamedKey::Enter) => {
                if is_multiline {
                    driver.insert_or_replace_selection("\n");
                    return Some(GeneratedTextInputEvent::Input);
                } else {
                    return Some(GeneratedTextInputEvent::Submit);
                }
            }
            Key::Character(s)
                if !mods.contains(Modifiers::CONTROL) && !mods.contains(Modifiers::META) =>
            {
                driver.insert_or_replace_selection(&s);
                return Some(GeneratedTextInputEvent::Input);
            }
            _ => {}
        };

        None
    }

    pub(crate) fn apply_apple_standard_keybinding(
        &mut self,
        font_ctx: &mut FontContext,
        layout_ctx: &mut LayoutContext<TextBrush>,
        shell_provider: &dyn ShellProvider,
        command: &str,
    ) -> Option<GeneratedTextInputEvent> {
        let is_multiline = self.is_multiline;
        let mut driver = self.driver(font_ctx, layout_ctx);

        match command {
            // Inserting Content

            // Inserts a backtab character.
            "insertBacktab:" => {}
            // Inserts a container break, such as a new page break.
            "insertContainerBreak:" => {}
            // Inserts a double quotation mark without substituting a curly quotation mark.
            "insertDoubleQuoteIgnoringSubstitution:" => {
                driver.insert_or_replace_selection("\"");
                return Some(GeneratedTextInputEvent::Input);
            }
            // Inserts a line break character.
            "insertLineBreak:" => {
                driver.insert_or_replace_selection("\n");
                return Some(GeneratedTextInputEvent::Input);
            }
            // Inserts a newline character.
            "insertNewline:" => {
                if is_multiline {
                    driver.insert_or_replace_selection("\n");
                    return Some(GeneratedTextInputEvent::Input);
                } else {
                    return Some(GeneratedTextInputEvent::Submit);
                }
            }
            // Inserts a newline character without invoking the field editor’s normal handling to end editing.
            "insertNewlineIgnoringFieldEditor:" => {
                driver.insert_or_replace_selection("\n");
                return Some(GeneratedTextInputEvent::Input);
            }
            // Inserts a paragraph separator.
            "insertParagraphSeparator:" => {
                driver.insert_or_replace_selection("\n");
                return Some(GeneratedTextInputEvent::Input);
            }
            "insertSingleQuoteIgnoringSubstitution:" => {
                driver.insert_or_replace_selection("'");
                return Some(GeneratedTextInputEvent::Input);
            }
            // Inserts a tab character.
            "insertTab:" | "insertTabIgnoringFieldEditor:" => {
                // Ignore for now seeing as parley has poor support for laying out tabs
            }
            // Inserts the text you specify.
            "insertText:" => {}

            // Deleting Content

            // Deletes content moving backward from the current insertion point.
            // TODO: handle deleteBackwardByDecomposingPreviousCharacter separately
            "deleteBackward:" | "deleteBackwardByDecomposingPreviousCharacter:" => {
                driver.backdelete();
                return Some(GeneratedTextInputEvent::Input);
            }
            "deleteForward:" => {
                driver.delete();
                return Some(GeneratedTextInputEvent::Input);
            }
            // Deletes content from the insertion point to the beginning of the current line.
            "deleteToBeginningOfLine:" => {
                if driver.editor.raw_selection().is_collapsed() {
                    driver.select_to_line_start();
                }
                driver.delete_selection();
                return Some(GeneratedTextInputEvent::Input);
            }
            // Deletes content from the insertion point to the beginning of the current paragraph.
            "deleteToEndOfLine:" => {
                if driver.editor.raw_selection().is_collapsed() {
                    driver.select_to_line_end();
                }
                driver.delete_selection();
                return Some(GeneratedTextInputEvent::Input);
            }
            "deleteToBeginningOfParagraph:" => {
                if driver.editor.raw_selection().is_collapsed() {
                    driver.select_to_hard_line_start();
                }
                driver.delete_selection();
                return Some(GeneratedTextInputEvent::Input);
            }

            // Deletes content from the insertion point to the end of the current line.
            "deleteToEndOfParagraph:" => {
                if driver.editor.raw_selection().is_collapsed() {
                    driver.select_to_hard_line_end();
                }
                driver.delete_selection();
                return Some(GeneratedTextInputEvent::Input);
            }
            // Deletes content from the insertion point to the end of the current paragraph.
            "deleteWordBackward:" => {
                driver.backdelete_word();
                return Some(GeneratedTextInputEvent::Input);
            }
            // Deletes the word preceding the current insertion point.
            "deleteWordForward:" => {
                driver.delete_word();
                return Some(GeneratedTextInputEvent::Input);
            }
            // Deletes the current selection, placing it in a temporary buffer, such as the Clipboard.
            "yank:" => {
                if let Some(text) = driver.editor.selected_text() {
                    let _ = shell_provider.set_clipboard_text(text.to_owned());
                    driver.delete_selection();
                    return Some(GeneratedTextInputEvent::Input);
                }
            }

            // Moving the Insertion Pointer

            // Moves the insertion pointer backward in the current content.
            "moveBackward:" => {
                driver.move_left(); // TODO: Bidi-aware
                return Some(GeneratedTextInputEvent::Select);
            }

            // Moves the insertion pointer down in the current content.
            "moveDown:" => {
                driver.move_down();
                return Some(GeneratedTextInputEvent::Select);
            }
            // Moves the insertion pointer forward in the current content.
            "moveForward:" => {
                driver.move_right();
                return Some(GeneratedTextInputEvent::Select);
            } // TODO: Bidi-aware

            // Moves the insertion pointer left in the current content.
            "moveLeft:" => {
                driver.move_left();
                return Some(GeneratedTextInputEvent::Select);
            }
            // Moves the insertion pointer right in the current content.
            "moveRight:" => {
                driver.move_right();
                return Some(GeneratedTextInputEvent::Select);
            }
            // Moves the insertion pointer up in the current content.
            "moveUp:" => {
                driver.move_up();
                return Some(GeneratedTextInputEvent::Select);
            }

            // Modifying the Selection

            // Extends the selection to include the content before the current selection.
            "moveBackwardAndModifySelection:" => {
                driver.select_left(); // TODO: Bidi-aware
                return Some(GeneratedTextInputEvent::Select);
            }
            // Extends the selection to include the content below the current selection.
            "moveDownAndModifySelection:" => {
                driver.select_down();
                return Some(GeneratedTextInputEvent::Select);
            }
            // Extends the selection to include the content after the current selection.
            "moveForwardAndModifySelection:" => {
                driver.select_right(); // TODO: Bidi-aware
                return Some(GeneratedTextInputEvent::Select);
            }
            // Extends the selection to include the content to the left of the current selection.
            "moveLeftAndModifySelection:" => {
                driver.select_left();
                return Some(GeneratedTextInputEvent::Select);
            }
            // Extends the selection to include the content to the right of the current selection.
            "moveRightAndModifySelection:" => {
                driver.select_right();
                return Some(GeneratedTextInputEvent::Select);
            }
            // Extends the selection to include the content above the current selection.
            "moveUpAndModifySelection:" => {
                driver.select_up();
                return Some(GeneratedTextInputEvent::Select);
            }

            // Changing the Selection
            "selectAll:" => {
                driver.select_all();
                return Some(GeneratedTextInputEvent::Select);
            }
            "selectLine:" => {
                driver.move_to_line_start();
                driver.select_to_line_end();
                return Some(GeneratedTextInputEvent::Select);
            }
            "selectParagraph:" => {
                driver.move_to_hard_line_start();
                driver.select_to_hard_line_end();
                return Some(GeneratedTextInputEvent::Select);
            }
            "selectWord:" => {
                // TODO
            }

            // Moving the Selection in Documents
            "moveToBeginningOfDocument:" => {
                driver.move_to_text_start();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveToBeginningOfDocumentAndModifySelection:" => {
                driver.select_to_text_start();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveToEndOfDocument:" => {
                driver.move_to_text_end();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveToEndOfDocumentAndModifySelection:" => {
                driver.move_to_text_end();
                return Some(GeneratedTextInputEvent::Select);
            }

            // Moving the Selection in Paragraphs
            "moveParagraphBackwardAndModifySelection:" => {}
            "moveParagraphForwardAndModifySelection:" => {}
            "moveToBeginningOfParagraph:" => {
                driver.move_to_hard_line_start();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveToBeginningOfParagraphAndModifySelection:" => {
                driver.select_to_hard_line_start();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveToEndOfParagraph:" => {
                driver.move_to_hard_line_end();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveToEndOfParagraphAndModifySelection:" => {
                driver.select_to_hard_line_end();
                return Some(GeneratedTextInputEvent::Select);
            }

            // Moving the Selection in Lines of Text
            "moveToBeginningOfLine:" => {
                driver.move_to_line_start();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveToBeginningOfLineAndModifySelection:" => {
                driver.select_to_line_start();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveToEndOfLine:" => {
                driver.move_to_line_end();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveToEndOfLineAndModifySelection:" => {
                driver.select_to_line_end();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveToLeftEndOfLine:" => {
                driver.move_to_text_start();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveToLeftEndOfLineAndModifySelection:" => {
                driver.select_to_line_start();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveToRightEndOfLine:" => {
                driver.move_to_line_end();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveToRightEndOfLineAndModifySelection:" => {
                driver.select_to_line_end();
                return Some(GeneratedTextInputEvent::Select);
            }

            // Moving the Selection by Word Boundaries
            "moveWordBackward:" => {
                driver.move_word_left();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveWordBackwardAndModifySelection:" => {
                driver.select_word_left();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveWordForward:" => {
                driver.move_word_right();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveWordForwardAndModifySelection:" => {
                driver.select_word_right();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveWordLeft:" => {
                driver.move_word_left();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveWordLeftAndModifySelection:" => {
                driver.select_word_left();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveWordRight:" => {
                driver.move_word_right();
                return Some(GeneratedTextInputEvent::Select);
            }
            "moveWordRightAndModifySelection:" => {
                driver.select_word_right();
                return Some(GeneratedTextInputEvent::Select);
            }

            // Scrolling Content

            // Scrolls the content down by a page.
            "scrollPageDown:" => {}
            // Scrolls the content up by a page.
            "scrollPageUp:" => {}
            // Scrolls the content down by a line.
            "scrollLineDown:" => {}
            // Scrolls the content up by a line.
            "scrollLineUp:" => {}
            // Scrolls the content to the beginning of the document.
            "scrollToBeginningOfDocument:" => {}
            // Scrolls the content to the end of the document.
            "scrollToEndOfDocument:" => {}
            // Moves the visible content region down by a page.
            "pageDown:" => {}
            // Moves the visible content region up by a page.
            "pageUp:" => {}
            // Moves the visible content region down by a page, and extends the current selection.
            "pageDownAndModifySelection:" => {}
            // Moves the visible content region up by a page, and extends the current selection.
            "pageUpAndModifySelection:" => {}
            // Moves the visible content region so the current selection is visually centered.
            "centerSelectionInVisibleArea:" => {}

            // Transposing Elements

            // Transposes the content around the current selection.
            "transpose:" => {}
            // Transposes the words around the current selection.
            "transposeWords:" => {}

            // Indenting Content
            // Indents the content at the current selection.
            "indent:" => {}

            // Canceling Operations
            // Cancels the current operation.
            "cancelOperation:" => {}

            // Supporting QuickLook
            // Invokes QuickLook to preview the current selection.
            "quickLookPreviewItems:" => {}

            // Supporting Writing Directions
            "makeBaseWritingDirectionLeftToRight:" => {}
            "makeBaseWritingDirectionNatural:" => {}
            "makeBaseWritingDirectionRightToLeft:" => {}
            "makeTextWritingDirectionLeftToRight:" => {}
            "makeTextWritingDirectionNatural:" => {}
            "makeTextWritingDirectionRightToLeft:" => {}

            // Changing Capitalization
            "capitalizeWord:" => {}
            "changeCaseOfLetter:" => {}
            "lowercaseWord:" => {}
            "uppercaseWord:" => {}

            // Supporting Marked Selections
            "setMark:" => {}
            "selectToMark:" => {}
            "deleteToMark:" => {}
            "swapWithMark:" => {}

            // Supporting Autocomplete
            "complete:" => {}

            // Instance Methods
            "showContextMenuForSelection:" => {}

            // Unknown command
            _ => {}
        };

        None
    }

    pub(crate) fn apply_ime_event(
        &mut self,
        font_ctx: &mut FontContext,
        layout_ctx: &mut LayoutContext<TextBrush>,
        event: BlitzImeEvent,
    ) -> Option<GeneratedTextInputEvent> {
        let mut driver = self.driver(font_ctx, layout_ctx);

        match event {
            BlitzImeEvent::Enabled => {
                // Do nothing
                None
            }
            BlitzImeEvent::Disabled => {
                driver.clear_compose();
                Some(GeneratedTextInputEvent::PreEditChange)
            }
            BlitzImeEvent::Commit(text) => {
                driver.clear_compose();
                driver.insert_or_replace_selection(&text);
                Some(GeneratedTextInputEvent::Input)
            }
            BlitzImeEvent::Preedit(text, cursor) => {
                if text.is_empty() {
                    driver.clear_compose();
                } else {
                    driver.set_compose(&text, cursor);
                }
                Some(GeneratedTextInputEvent::PreEditChange)
            }
            BlitzImeEvent::DeleteSurrounding {
                before_bytes,
                after_bytes,
            } => {
                let changed = driver.delete_surrounding(before_bytes, after_bytes);
                changed.then_some(GeneratedTextInputEvent::Input)
            }
        }
    }
}

/// Parley's editor driver, with the editing methods replaced by ones that also edit a password
/// input's value. The editor of a password input only holds a mask of the value, one
/// [`PASSWORD_MASK`] per character, so every edit is made to both.
struct EditDriver<'a> {
    driver: PlainEditorDriver<'a, TextBrush>,
    secret: Option<&'a mut String>,
}

impl<'a> Deref for EditDriver<'a> {
    type Target = PlainEditorDriver<'a, TextBrush>;
    fn deref(&self) -> &Self::Target {
        &self.driver
    }
}

impl DerefMut for EditDriver<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.driver
    }
}

impl EditDriver<'_> {
    const MASK_LEN: usize = PASSWORD_MASK.len_utf8();

    /// Whether the value is masked. If it is, any composing text is dropped first, which leaves
    /// the editor holding exactly one mask character per character of the value.
    fn is_masked(&mut self) -> bool {
        if self.secret.is_some() && self.driver.editor.is_composing() {
            self.driver.clear_compose();
        }
        self.secret.is_some()
    }

    fn insert_or_replace_selection(&mut self, s: &str) {
        if !self.is_masked() {
            return self.driver.insert_or_replace_selection(s);
        }
        let selected = self.driver.editor.raw_selection().text_range();
        if let Some(secret) = self.secret.as_deref_mut() {
            let start = char_to_byte(secret, selected.start / Self::MASK_LEN);
            let end = char_to_byte(secret, selected.end / Self::MASK_LEN);
            secret.replace_range(start..end, s);
        }
        self.driver.insert_or_replace_selection(&mask(s));
    }

    /// Runs a deletion on the editor and removes the same characters from a masked value.
    fn remove(&mut self, delete: impl FnOnce(&mut PlainEditorDriver<'_, TextBrush>)) {
        if !self.is_masked() {
            return delete(&mut self.driver);
        }
        let len_before = self.driver.editor.raw_text().len();
        delete(&mut self.driver);
        let editor = &self.driver.editor;
        // Every deletion removes a single run of text and leaves the caret where the run began.
        let start = editor.raw_selection().text_range().start / Self::MASK_LEN;
        let removed = len_before.saturating_sub(editor.raw_text().len()) / Self::MASK_LEN;
        if let Some(secret) = self.secret.as_deref_mut() {
            let range = char_to_byte(secret, start)..char_to_byte(secret, start + removed);
            secret.replace_range(range, "");
        }
    }

    fn delete_selection(&mut self) {
        self.remove(|driver| driver.delete_selection());
    }

    fn delete(&mut self) {
        self.remove(|driver| driver.delete());
    }

    fn backdelete(&mut self) {
        self.remove(|driver| driver.backdelete());
    }

    // A mask has no words in it: the whole of it counts as one, as it does in browsers.

    fn delete_word(&mut self) {
        let masked = self.secret.is_some();
        self.remove(|driver| {
            if masked && driver.editor.raw_selection().is_collapsed() {
                driver.select_to_text_end();
                driver.delete_selection();
            } else {
                driver.delete_word();
            }
        });
    }

    fn backdelete_word(&mut self) {
        let masked = self.secret.is_some();
        self.remove(|driver| {
            if masked && driver.editor.raw_selection().is_collapsed() {
                driver.select_to_text_start();
                driver.delete_selection();
            } else {
                driver.backdelete_word();
            }
        });
    }

    fn move_word_left(&mut self) {
        match self.secret {
            Some(_) => self.driver.move_to_text_start(),
            None => self.driver.move_word_left(),
        }
    }

    fn move_word_right(&mut self) {
        match self.secret {
            Some(_) => self.driver.move_to_text_end(),
            None => self.driver.move_word_right(),
        }
    }

    fn select_word_left(&mut self) {
        match self.secret {
            Some(_) => self.driver.select_to_text_start(),
            None => self.driver.select_word_left(),
        }
    }

    fn select_word_right(&mut self) {
        match self.secret {
            Some(_) => self.driver.select_to_text_end(),
            None => self.driver.select_word_right(),
        }
    }

    /// Deletes `before` bytes of text before the selection and `after` bytes after it, as a
    /// soft keyboard asks to when it corrects a word or deletes past what it is composing.
    /// The counts are in bytes of the value: of the secret for a masked value. Returns whether
    /// anything was deleted.
    fn delete_surrounding(&mut self, before: usize, after: usize) -> bool {
        let len_before = self.driver.editor.raw_text().len();
        let (before, after) = if self.is_masked() {
            self.masked_lengths(before, after)
        } else {
            (before, after)
        };
        if let Some(after) = NonZeroUsize::new(after) {
            self.remove(|driver| driver.delete_bytes_after_selection(after));
        }
        if let Some(before) = NonZeroUsize::new(before) {
            self.remove(|driver| driver.delete_bytes_before_selection(before));
        }
        self.driver.editor.raw_text().len() != len_before
    }

    /// Byte counts in the secret around the selection, as byte counts in the mask.
    fn masked_lengths(&self, before: usize, after: usize) -> (usize, usize) {
        let Some(secret) = self.secret.as_deref() else {
            return (before, after);
        };
        let selected = self.driver.editor.raw_selection().text_range();
        let start = char_to_byte(secret, selected.start / Self::MASK_LEN);
        let end = char_to_byte(secret, selected.end / Self::MASK_LEN);
        // Only whole characters: a count that ends inside one stops short of it.
        let mut from = start.saturating_sub(before);
        while !secret.is_char_boundary(from) {
            from += 1;
        }
        let mut to = (end + after).min(secret.len());
        while !secret.is_char_boundary(to) {
            to -= 1;
        }
        let chars_before = secret[from..start].chars().count();
        let chars_after = secret[end..to].chars().count();
        (chars_before * Self::MASK_LEN, chars_after * Self::MASK_LEN)
    }

    fn set_compose(&mut self, text: &str, cursor: Option<(usize, usize)>) {
        if self.secret.is_none() {
            return self.driver.set_compose(text, cursor);
        }
        // The composing text is masked too. It only joins the value once it is committed.
        let masked_offset = |offset: usize| byte_to_char(text, offset) * Self::MASK_LEN;
        let cursor = cursor.map(|(start, end)| (masked_offset(start), masked_offset(end)));
        self.driver.set_compose(&mask(text), cursor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_commit_replaces_preedit() {
        for committed in ["完成", ""] {
            for cursor in [Some((3, 3)), None] {
                let mut input = TextInputData::new(false, false);
                let mut font_ctx = FontContext::new();
                let mut layout_ctx = LayoutContext::new();
                input.apply_ime_event(
                    &mut font_ctx,
                    &mut layout_ctx,
                    BlitzImeEvent::Preedit("仮".into(), cursor),
                );
                input.apply_ime_event(
                    &mut font_ctx,
                    &mut layout_ctx,
                    BlitzImeEvent::Commit(committed.into()),
                );
                assert_eq!(input.editor.text(), committed);
                input.apply_ime_event(&mut font_ctx, &mut layout_ctx, BlitzImeEvent::Disabled);
                assert_eq!(input.editor.text(), committed);
            }
        }
    }

    #[test]
    fn ime_commit_without_preedit() {
        let mut input = TextInputData::new(false, false);
        input.apply_ime_event(
            &mut FontContext::new(),
            &mut LayoutContext::new(),
            BlitzImeEvent::Commit("text".into()),
        );
        assert_eq!(input.editor.text(), "text");
    }

    /// Types `typed` as a soft keyboard does, then deletes around the caret at its end.
    fn delete_surrounding(password: bool, typed: &str, before: usize, after: usize) -> String {
        let mut input = TextInputData::new(false, password);
        let mut font_ctx = FontContext::new();
        let mut layout_ctx = LayoutContext::new();
        let mut ime = |input: &mut TextInputData, event| {
            input.apply_ime_event(&mut font_ctx, &mut layout_ctx, event)
        };
        ime(&mut input, BlitzImeEvent::Commit(typed.into()));
        let changed = ime(
            &mut input,
            BlitzImeEvent::DeleteSurrounding {
                before_bytes: before,
                after_bytes: after,
            },
        );
        assert_eq!(changed.is_some(), before + after > 0);
        input.value()
    }

    #[test]
    fn ime_deletes_before_the_caret() {
        assert_eq!(delete_surrounding(false, "hello", 2, 0), "hel");
        assert_eq!(delete_surrounding(false, "naïve", 4, 0), "na");
        assert_eq!(delete_surrounding(false, "hi", 9, 0), "");
    }

    #[test]
    fn ime_deletes_from_a_password_by_its_value() {
        assert_eq!(delete_surrounding(true, "pässword", 6, 0), "pä");
        assert_eq!(delete_surrounding(true, "pw", 1, 0), "p");
    }
}
