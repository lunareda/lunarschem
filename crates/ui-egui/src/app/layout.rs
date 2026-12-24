// SPDX-License-Identifier: GPL-3.0-or-later
//! Saving, restoring and resetting the panel layout (ADR 0014).

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::panel::{PanelId, SavedLayout, forget_dock_sizes};
use crate::shell::auto_collapse::SideDocks;
use crate::shell::toolbar_prefs::ToolbarPrefs;
use ferroschem_engine::HostRequest;

impl FerroSchemUi {
    /// The layout to store. What a dock or a narrow window collapsed is stored
    /// as the user left it.
    #[must_use]
    pub fn saved_layout(&self) -> SavedLayout {
        let mut saved = self.panels.to_saved();
        self.save_side_choices(&mut saved);
        saved.set_toolbar(self.toolbar_prefs.to_value());
        saved.set_home_menu_collapsed(self.home_menu_collapsed);
        saved
    }

    /// Restore a stored layout. Nothing is run, fetched or focused by it, and
    /// the next automatic fit uses the restored panels.
    pub fn apply_saved_layout(&mut self, saved: &SavedLayout) {
        // Reading the Assistant's key waits until the user turns to it.
        if saved.panel(PanelId::Assistant).and_then(|p| p.open) == Some(true)
            && !self.panels.assistant.open
        {
            self.assistant.defer_secret = true;
        }
        self.replace_layout(saved);
        if let Some(toolbar) = saved.toolbar() {
            self.toolbar_prefs = ToolbarPrefs::from_value(toolbar);
        }
        if let Some(collapsed) = saved.home_menu_collapsed() {
            self.home_menu_collapsed = collapsed;
        }
        // Nothing measured so far says where the canvas will be.
        self.last_layout = ShellLayoutSnapshot::default();
        self.pending_fit = true;
        self.refit_on_viewport_change = true;
        if self.has_schematic() && self.panel_open_here(PanelId::Netlist) {
            self.refresh_netlist_preview();
        }
    }

    /// Put the main panels and docks back to their defaults. Pinned copies and
    /// document windows are left alone.
    pub fn reset_panel_layout(&mut self) {
        self.replace_layout(&SavedLayout::default());
    }

    fn replace_layout(&mut self, saved: &SavedLayout) {
        self.side_docks = SideDocks::restored(saved);
        // A canvas that is narrow now collapses the cards again.
        self.last_narrow_viewport = false;
        self.change_panels(|panels| panels.apply_saved(saved));
    }

    /// Whether a drag or resize may be under way, when hosts should not write.
    #[must_use]
    pub const fn pointer_held(&self) -> bool {
        self.pointer_held
    }

    /// Layout work to do before a frame is drawn.
    pub(crate) fn begin_layout_frame(&mut self, ctx: &egui::Context) {
        let (held, pressed_at) = ctx.input(|i| {
            let pressed = i.pointer.primary_pressed();
            (
                i.pointer.any_down(),
                i.pointer.interact_pos().filter(|_| pressed),
            )
        });
        self.pointer_held = held;
        // A press on a restored Assistant is the user turning to it.
        if let Some((pos, rect)) = pressed_at.zip(self.last_layout.assistant_panel_rect)
            && rect.contains(pos)
        {
            self.assistant.defer_secret = false;
        }
        self.share_sources();
        // An agent asked through `ui.layout.reset` (engine `host.rs`).
        for request in self.session.take_host_requests() {
            match request {
                HostRequest::ResetLayout => self.reset_panel_layout(),
                HostRequest::ModelFetch { .. } => self.start_model_download(request),
                _ => {}
            }
        }
        // A chat turn that asked for a download goes on once it is answered.
        self.poll_assistant_downloads();
        if self.panels.take_dock_reset() {
            forget_dock_sizes(ctx);
        }
    }
}
