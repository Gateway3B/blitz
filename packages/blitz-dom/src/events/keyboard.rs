use crate::{BaseDocument, node::GeneratedTextInputEvent, util::ACTION_MOD};
use blitz_traits::node_id::NodeId;
use blitz_traits::{
    SmolStr,
    events::{BlitzBeforeInputEvent, BlitzImeEvent, BlitzInputEvent, BlitzKeyEvent, DomEventData},
};
use keyboard_types::{Key, Modifiers, NamedKey};
use markup5ever::local_name;

pub(super) enum KeyboardOrTextInputEvent {
    KeyPress(BlitzKeyEvent),
    AppleStandardKeyBinding(SmolStr),
}

pub(crate) fn handle_key_or_input_event(
    doc: &mut BaseDocument,
    target: NodeId,
    event: KeyboardOrTextInputEvent,
) {
    if let KeyboardOrTextInputEvent::KeyPress(event) = &event {
        if doc.handle_select_key(event) {
            return;
        }
        // Escape closes the topmost `auto` popover
        if event.key == Key::Named(NamedKey::Escape)
            && event.state.is_pressed()
            && doc.close_topmost_auto_popover()
        {
            return;
        }
        // The system's Back closes it too, as in Chrome on Android, and with none open it
        // leaves the app (a page that has its own history handles Back itself).
        if event.key == Key::Named(NamedKey::BrowserBack) && event.state.is_pressed() {
            if !doc.close_topmost_auto_popover() {
                doc.shell_provider.leave_on_back();
            }
            return;
        }
        // Keys the focused element does not take scroll (see `keyboard_scroll.rs`).
        if doc.scroll_with_key(event) {
            return;
        }
        if event.key == Key::Named(NamedKey::Tab) {
            let backwards = event.modifiers.contains(Modifiers::SHIFT);
            if backwards {
                doc.focus_prev_node();
            } else {
                doc.focus_next_node();
            }
            return;
        }

        // Handle copy (Ctrl+C/Cmd+C) for text selection when no text input is focused
        if event.state.is_pressed() {
            let action_mod = event.modifiers.contains(ACTION_MOD);
            if action_mod {
                if let Key::Character(c) = &event.key {
                    if c.to_lowercase() == "c" {
                        // Check if we have a text selection (and no focused text input)
                        let has_focused_text_input = doc.focus_node_id.is_some_and(|id| {
                            doc.get_node(id)
                                .and_then(|n| n.element_data())
                                .is_some_and(|e| e.text_input_data().is_some())
                        });

                        if !has_focused_text_input {
                            if let Some(text) = doc.get_selected_text() {
                                let _ = doc.shell_provider.set_clipboard_text(text);
                                return;
                            }
                        }
                    }
                }
            }
        }
    }

    if let Some(node_id) = doc.focus_node_id {
        if target != node_id {
            return;
        }

        if let KeyboardOrTextInputEvent::KeyPress(event) = &event
            && event.state.is_pressed()
            && !doc.nodes[node_id].attr(local_name!("disabled")).is_some()
            && doc.step_range_with_key(node_id, &event.key)
        {
            return;
        }

        // A key in a text field can move the caret or the selection without an input event.
        doc.damage_node(node_id);
        let node = &mut doc.nodes[node_id];
        let Some(element_data) = node.element_data_mut() else {
            return;
        };

        if let Some(input_data) = element_data.text_input_data_mut() {
            let generated_event = match event {
                KeyboardOrTextInputEvent::KeyPress(blitz_key_event) => input_data
                    .apply_keypress_event(
                        &mut doc.font_ctx.lock().unwrap(),
                        &mut doc.layout_ctx,
                        &*doc.shell_provider,
                        blitz_key_event,
                    ),
                KeyboardOrTextInputEvent::AppleStandardKeyBinding(command) => input_data
                    .apply_apple_standard_keybinding(
                        &mut doc.font_ctx.lock().unwrap(),
                        &mut doc.layout_ctx,
                        &*doc.shell_provider,
                        &command,
                    ),
            };

            if let Some(generated_event) = generated_event {
                doc.apply_generated_text_input_event(node_id, generated_event);
            }
        }
    }
}

impl BaseDocument {
    /// The edit `data` (a key press, an IME's commit, a paste) would make to the focused text
    /// field `target`, announced to the page first as a cancelable `beforeinput`; `None` if
    /// it is not an edit (a key that moves the caret, a shortcut, a composition still going).
    pub fn before_input_for(
        &self,
        target: NodeId,
        data: &DomEventData,
    ) -> Option<BlitzBeforeInputEvent> {
        if self.focus_node_id != Some(target) {
            return None;
        }
        let node = self.get_node(target)?;
        if node.attr(local_name!("disabled")).is_some()
            || node.attr(local_name!("readonly")).is_some()
        {
            return None;
        }
        let input = node.element_data()?.text_input_data()?;
        let edit = |input_type: &str, data: Option<String>| {
            Some(BlitzBeforeInputEvent {
                input_type: SmolStr::new(input_type),
                data,
                is_composing: false,
                value: input.raw_value(),
            })
        };
        match data {
            DomEventData::KeyDown(event) if event.state.is_pressed() => {
                let action_mod = event.modifiers.contains(ACTION_MOD);
                match &event.key {
                    // A cut is an edit only when something is selected; a paste is announced
                    // when the clipboard's text arrives (`insertFromPaste`).
                    Key::Character(c) if action_mod => match c.to_lowercase().as_str() {
                        "x" if input.editor.selected_text().is_some() => edit("deleteByCut", None),
                        _ => None,
                    },
                    Key::Character(c) if c == "\n" => input
                        .is_multiline
                        .then(|| edit("insertLineBreak", None))
                        .flatten(),
                    Key::Named(NamedKey::Enter) => input
                        .is_multiline
                        .then(|| edit("insertLineBreak", None))
                        .flatten(),
                    Key::Character(c)
                        if !event.modifiers.contains(Modifiers::CONTROL)
                            && !event.modifiers.contains(Modifiers::META) =>
                    {
                        edit("insertText", Some(c.to_string()))
                    }
                    #[cfg(not(target_os = "macos"))]
                    Key::Named(NamedKey::Backspace) => edit(
                        if action_mod {
                            "deleteWordBackward"
                        } else {
                            "deleteContentBackward"
                        },
                        None,
                    ),
                    Key::Named(NamedKey::Delete) => edit(
                        if action_mod {
                            "deleteWordForward"
                        } else {
                            "deleteContentForward"
                        },
                        None,
                    ),
                    _ => None,
                }
            }
            DomEventData::Ime(BlitzImeEvent::Commit(text)) => {
                edit("insertText", Some(text.clone()))
            }
            _ => None,
        }
    }

    pub(crate) fn apply_generated_text_input_event(
        &mut self,
        node_id: NodeId,
        event: GeneratedTextInputEvent,
    ) {
        let node = &mut self.nodes[node_id];
        let element_data = node
            .element_data_mut()
            .expect("apply_generated_text_input_event called on a node that is not an element");
        let input_data = element_data
            .text_input_data_mut()
            .expect("apply_generated_text_input_event called on a node that is not a text input");

        match event {
            GeneratedTextInputEvent::Input => {
                let value = input_data.raw_value();
                self.queue_ua_event(node_id, DomEventData::Input(BlitzInputEvent { value }));
                self.flush_placeholder_shown(node_id);
                self.shell_provider.request_redraw();
            }
            // Text that is being composed hides the placeholder too.
            GeneratedTextInputEvent::PreEditChange => {
                self.flush_placeholder_shown(node_id);
                self.shell_provider.request_redraw();
            }
            GeneratedTextInputEvent::Select => {
                self.shell_provider.request_redraw();
            }
            GeneratedTextInputEvent::Submit => {
                // TODO: Generate submit event that can be handled by script
                implicit_form_submission(self, node_id);
            }
        }
    }
}

/// https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#field-that-blocks-implicit-submission
fn implicit_form_submission(doc: &mut BaseDocument, text_target: NodeId) {
    let Some(&form_owner_id) = doc.controls_to_form.get(&text_target) else {
        return;
    };
    if doc
        .controls_to_form
        .iter()
        .filter(|(_control_id, form_id)| **form_id == form_owner_id)
        .filter_map(|(control_id, _)| doc.nodes.get(*control_id)?.element_data())
        .filter(|element_data| {
            element_data.attr(local_name!("type")).is_some_and(|t| {
                matches!(
                    t,
                    "text"
                        | "search"
                        | "email"
                        | "url"
                        | "tel"
                        | "password"
                        | "date"
                        | "month"
                        | "week"
                        | "time"
                        | "datetime-local"
                        | "number"
                )
            })
        })
        .count()
        > 1
    {
        return;
    }

    doc.request_submit(form_owner_id, form_owner_id);
}
