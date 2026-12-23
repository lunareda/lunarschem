// SPDX-License-Identifier: GPL-3.0-or-later
//! Letting assistive technology and desktop automation set a text field's value.
//!
//! egui reports a text field to the platform accessibility layer, but does not act on the
//! "set value" request that screen readers, voice control and desktop agents send to fill a
//! field in (it does so only for sliders and drag values). Without it, such a tool cannot type
//! into any of FerroSchem's forms unless it can first give the window keyboard focus.
//! Likewise, pressing a field through the accessibility layer does not give it keyboard focus,
//! so such a tool cannot type into it either. [`AcceptSetValue::accept_set_value`] adds both:
//! call it on the response of every text field with the same buffer the field edits.
//!
//! The platform adapter must pass the request on: the macOS adapter used here drops value
//! writes, so on macOS tools press the field and type.

use egui::text::{CCursor, CCursorRange};
use egui::{Context, Id, Response, TextBuffer, TextEdit, Ui};

/// Put the cursor (or a selection) in the text field `id`.
pub(crate) fn select_text(ctx: &Context, id: Id, start: usize, end: usize) {
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(start),
        CCursor::new(end),
    )));
    state.store(ctx, id);
}

/// See the module docs.
pub trait AcceptSetValue {
    /// Apply a pending accessibility "set value" request for this field to `text`, marking
    /// the response changed, and tell the accessibility layer the field accepts the request.
    fn accept_set_value(self, ui: &Ui, text: &mut dyn TextBuffer) -> Self;

    /// Whether a field that applies its text when it loses focus should apply it now: it lost
    /// focus, or its text was just set through the accessibility layer (which never gives it
    /// focus).
    fn commits(&self, ui: &Ui) -> bool;
}

impl AcceptSetValue for Response {
    fn accept_set_value(mut self, ui: &Ui, text: &mut dyn TextBuffer) -> Self {
        let requested = set_value_request(ui, &self);
        if let Some(value) = requested
            && text.is_mutable()
            && text.as_str() != value
        {
            text.replace_with(&value);
            self.mark_changed();
            let pass = ui.ctx().cumulative_pass_nr();
            ui.ctx()
                .data_mut(|d| d.insert_temp(self.id.with(SET_THIS_PASS), pass));
        }
        // Pressing a field through the accessibility layer arrives as a click, which egui only
        // turns into keyboard focus for a pointer press; focus it, as a pointer press would.
        if pressed(ui, &self) {
            self.request_focus();
        }
        advertise(ui, &self);
        self
    }

    fn commits(&self, ui: &Ui) -> bool {
        let pass = ui.ctx().cumulative_pass_nr();
        self.lost_focus()
            || ui
                .ctx()
                .data(|d| d.get_temp::<u64>(self.id.with(SET_THIS_PASS)))
                == Some(pass)
    }
}

/// Key under the field's id for the pass its text was last set through accessibility.
const SET_THIS_PASS: &str = "accesskit_set_value_pass";

#[cfg(not(target_arch = "wasm32"))]
fn pressed(ui: &Ui, response: &Response) -> bool {
    ui.input(|i| i.has_accesskit_action_request(response.id, egui::accesskit::Action::Click))
}

#[cfg(not(target_arch = "wasm32"))]
fn set_value_request(ui: &Ui, response: &Response) -> Option<String> {
    use egui::accesskit::{Action, ActionData};
    ui.input(|i| {
        i.accesskit_action_requests(response.id, Action::SetValue)
            .filter_map(|request| match &request.data {
                Some(ActionData::Value(value)) => Some(value.to_string()),
                _ => None,
            })
            .last()
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn advertise(ui: &Ui, response: &Response) {
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.add_action(egui::accesskit::Action::SetValue);
    });
}

/// The browser build has no platform accessibility requests to answer.
#[cfg(target_arch = "wasm32")]
fn pressed(_ui: &Ui, _response: &Response) -> bool {
    false
}

#[cfg(target_arch = "wasm32")]
fn set_value_request(_ui: &Ui, _response: &Response) -> Option<String> {
    None
}

#[cfg(target_arch = "wasm32")]
fn advertise(_ui: &Ui, _response: &Response) {}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use egui::accesskit::{Action, ActionData, ActionRequest};
    use egui::{Context, Event, Id, RawInput, TextEdit};

    use super::*;

    /// A desktop agent filling in a form sends "set value" to the field; the buffer takes it.
    #[test]
    fn accessibility_tools_can_fill_in_and_focus_a_text_field() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut text = String::from("old");
        let changed = std::cell::Cell::new(false);
        let committed = std::cell::Cell::new(false);
        let run = |events: Vec<Event>, text: &mut String| {
            let input = RawInput {
                events,
                ..RawInput::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let response = ui
                        .add(TextEdit::singleline(text).id(Id::new("field")))
                        .accept_set_value(ui, text);
                    changed.set(changed.get() | response.changed());
                    committed.set(committed.get() | response.commits(ui));
                });
            });
        };
        run(Vec::new(), &mut text);
        let request = ActionRequest {
            action: Action::SetValue,
            target: egui::accesskit::NodeId(Id::new("field").value()),
            data: Some(ActionData::Value("/tmp/new".into())),
        };
        run(vec![Event::AccessKitActionRequest(request)], &mut text);
        assert_eq!(text, "/tmp/new");
        assert!(changed.get());
        assert!(
            committed.get(),
            "a field that applies on focus loss applies a value set this way"
        );

        // Pressing the field through the accessibility layer gives it keyboard focus.
        let press = ActionRequest {
            action: Action::Click,
            target: egui::accesskit::NodeId(Id::new("field").value()),
            data: None,
        };
        run(vec![Event::AccessKitActionRequest(press)], &mut text);
        run(Vec::new(), &mut text);
        assert!(ctx.memory(|m| m.has_focus(Id::new("field"))));
    }
}
