// SPDX-License-Identifier: GPL-3.0-or-later
//! The view's own toolbar controls, shared by every host: the display mode, and the ruler, net,
//! section, and gate tools. Only one pointer tool is on at a time.

use egui::{ComboBox, RichText, Ui};

use crate::chrome::ControlSink;
use crate::look::DisplayMode;
use crate::view::LayoutViewState;

/// A tool that takes clicks on the layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Ruler,
    Net,
    Section,
}

impl LayoutViewState {
    /// Switch `tool` on, or off when it is on; the others go off.
    pub fn toggle_tool(&mut self, tool: Tool) {
        let on = !self.tool_on(tool);
        self.ruler.active = on && tool == Tool::Ruler;
        if !self.ruler.active {
            self.ruler.draft_start = None;
        }
        self.analysis.net_tool = on && tool == Tool::Net;
        if !self.analysis.net_tool {
            self.analysis.net_seed = None;
        }
        self.analysis.section.active = on && tool == Tool::Section;
        if !self.analysis.section.active {
            self.analysis.section.draft_start = None;
        }
    }

    #[must_use]
    pub fn tool_on(&self, tool: Tool) -> bool {
        match tool {
            Tool::Ruler => self.ruler.active,
            Tool::Net => self.analysis.net_tool,
            Tool::Section => self.analysis.section.active,
        }
    }

    /// Show layers as `mode` does from now on, for this layout and the next.
    pub fn set_mode(&mut self, mode: DisplayMode) {
        self.mode = mode;
        self.mode_chosen = true;
    }
}

/// The mode picker and tool buttons, laid out in the current row.
pub fn view_tools(ui: &mut Ui, state: &mut LayoutViewState, sink: &mut dyn ControlSink) {
    let mut mode = state.mode;
    let combo = ComboBox::from_id_salt("layout.mode")
        .selected_text(mode.label())
        .show_ui(ui, |ui| {
            for m in DisplayMode::ALL {
                ui.selectable_value(&mut mode, m, m.label())
                    .on_hover_text(m.hint());
            }
        });
    let combo = combo.response.on_hover_text(state.mode.hint());
    sink.register_rect("layout.mode", combo.rect);
    if mode != state.mode {
        state.set_mode(mode);
    }
    for (tool, label, id, hint) in [
        (
            Tool::Ruler,
            "Ruler",
            "layout.ruler",
            "Measure distance (R), clear (K)",
        ),
        (
            Tool::Net,
            "Net",
            "layout.net",
            "Click a wire to highlight its whole net (N)",
        ),
        (
            Tool::Section,
            "Section",
            "layout.section",
            "Click two points to see the cut through the layer stack (X)",
        ),
    ] {
        let r = ui
            .selectable_label(state.tool_on(tool), RichText::new(label).small())
            .on_hover_text(hint);
        if r.clicked() {
            state.toggle_tool(tool);
        }
        sink.register_rect(id, r.rect);
    }
    if !state.ruler.rulers.is_empty() {
        let clr = ui.small_button("Clear").on_hover_text("Clear rulers (K)");
        if clr.clicked() {
            state.ruler.clear();
        }
        sink.register_rect("layout.ruler_clear", clr.rect);
    }
    let g = ui
        .checkbox(&mut state.analysis.show_gates, "Gates")
        .on_hover_text("Mark transistors: N or P, with width and length on hover");
    sink.register_rect("layout.gates", g.rect);
}
