// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless harness shared by the docking tests.

// Each test binary uses its own part of the harness.
#![allow(dead_code)]

pub mod os_windows;

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use ferroschem_ui_egui::components::panel::spec;
use ferroschem_ui_egui::{FerroSchemUi, NetlistExportFormat, PanelId, PanelPlacement};

pub const W: f32 = 1280.0;
pub const H: f32 = 800.0;

pub const PLACEMENTS: [(PanelPlacement, &str); 5] = [
    (PanelPlacement::DockLeft, "left"),
    (PanelPlacement::DockRight, "right"),
    (PanelPlacement::DockBottom, "bottom"),
    (PanelPlacement::Floating, "float"),
    (PanelPlacement::FullTab, "tab"),
];

/// The panels that open, close and go to any of their places. The two side
/// panels, always there, have tests of their own in `side_panels.rs`.
pub const WORKSPACE: [PanelId; 7] = [
    PanelId::ScriptConsole,
    PanelId::Netlist,
    PanelId::Waveforms,
    PanelId::Erc,
    PanelId::FindReplace,
    PanelId::SimSetup,
    PanelId::Assistant,
];

pub const RAW: &[u8] = b"Title: test\nDate: today\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(vin)\tvoltage\nValues:\n0\t0.0\n\t0.0\n1\t1.0e-3\n\t5.0\n";

pub struct Harness {
    pub ctx: egui::Context,
    pub app: FerroSchemUi,
    pub size: Vec2,
}

impl Harness {
    pub fn new() -> Self {
        let mut harness = Self {
            ctx: egui::Context::default(),
            app: FerroSchemUi::new(),
            size: Vec2::new(W, H),
        };
        harness.idle(3);
        harness
    }

    pub fn frame(&mut self, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..RawInput::default()
        };
        let app = &mut self.app;
        let _ = self.ctx.run(input, |ctx| app.ui(ctx));
    }

    pub fn idle(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame(Vec::new());
        }
    }

    pub fn button(&mut self, pos: Pos2, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    pub fn click(&mut self, id: &str) -> Result<(), String> {
        let pos = self.control(id)?.center();
        self.frame(vec![Event::PointerMoved(pos)]);
        // A new tooltip can cover its widget until egui has sized it.
        self.idle(2);
        self.button(pos, true);
        self.button(pos, false);
        self.idle(30);
        Ok(())
    }

    /// Drag over 30 frames, as a real pointer does.
    pub fn drag(&mut self, from: Pos2, to: Pos2) {
        self.frame(vec![Event::PointerMoved(from)]);
        self.button(from, true);
        for step in 1..=30_u8 {
            let pos = from.lerp(to, f32::from(step) / 30.0);
            self.frame(vec![Event::PointerMoved(pos)]);
        }
        self.button(to, false);
        self.idle(2);
    }

    pub fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
        self.idle(2);
    }

    pub fn control(&self, id: &str) -> Result<Rect, String> {
        self.app
            .last_layout
            .control_rects
            .get(id)
            .copied()
            .ok_or_else(|| format!("missing control `{id}`"))
    }

    pub fn has(&self, id: &str) -> bool {
        self.app.last_layout.registered_controls.contains(id)
    }

    pub fn rect(&self, id: PanelId) -> Option<Rect> {
        self.app.last_layout.panel_rects.get(prefix(id)).copied()
    }

    pub fn canvas(&self) -> Result<Rect, String> {
        self.app
            .last_layout
            .canvas_rect
            .ok_or("no canvas".to_owned())
    }

    pub fn open(&mut self, id: PanelId, placement: PanelPlacement) {
        if id == PanelId::Assistant {
            self.app.set_show_ai_features(true);
        }
        self.app.set_panel_placement(id, placement);
        match id {
            PanelId::ScriptConsole => self.app.open_script_console(),
            PanelId::Netlist => self.app.open_netlist_preview(NetlistExportFormat::Spice),
            _ => self.app.open_panel(id),
        }
        self.idle(10);
    }
}

pub const fn prefix(id: PanelId) -> &'static str {
    spec(id).id_prefix
}

/// The entries of [`PLACEMENTS`] that `id` may be moved to.
pub fn placements(id: PanelId) -> impl Iterator<Item = (PanelPlacement, &'static str)> {
    PLACEMENTS
        .into_iter()
        .filter(move |(placement, _)| spec(id).allowed.contains(placement))
}

/// A control each panel's body always draws.
pub const fn body_control(id: PanelId) -> &'static str {
    match id {
        PanelId::Browser => "browser.palette",
        // Drawn for a fresh document.
        PanelId::Inspector => "inspector.toggle",
        PanelId::ScriptConsole => "script_console.editor",
        PanelId::Netlist => "netlist_preview.format.spice",
        PanelId::Waveforms => "waveform.plot",
        PanelId::Erc => "erc.rerun",
        PanelId::FindReplace => "find.query",
        PanelId::SimSetup => "sim.drawer.tab.log",
        PanelId::Assistant => "ai.composer.input",
        PanelId::Digital => "digital.open",
        PanelId::LayoutChecks => "layout_checks.run",
        PanelId::Layout => "layout.open",
        PanelId::Workspace => "workspace_explorer.filter",
        PanelId::History => "history.panel.search",
    }
}
