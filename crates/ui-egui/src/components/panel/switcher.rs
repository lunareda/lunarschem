// SPDX-License-Identifier: GPL-3.0-or-later
//! The one `Left | Right | Bottom | Float | Tab` placement switcher.

use egui::{Rect, TextStyle, Ui};

use super::state::PanelPlacement;
use crate::components::button::UiButton;
use crate::style::icons::IconId;
use crate::style::theme::UiTheme;

/// A switcher entry; `None` is "Off".
pub type PlacementChoice = Option<PanelPlacement>;

const ENTRIES: [(PlacementChoice, &str, &str, IconId); 7] = [
    (None, "Off", "Close", IconId::Close),
    (
        Some(PanelPlacement::DockLeft),
        "Left",
        "Dock Left",
        IconId::SplitLeft,
    ),
    (
        Some(PanelPlacement::DockRight),
        "Right",
        "Dock Right",
        IconId::SplitRight,
    ),
    (
        Some(PanelPlacement::DockBottom),
        "Bottom",
        "Dock Bottom",
        IconId::DockBottom,
    ),
    (
        Some(PanelPlacement::Floating),
        "Float",
        "Floating Window",
        IconId::WindowFloat,
    ),
    (
        Some(PanelPlacement::FullTab),
        "Tab",
        "Open as Full Tab",
        IconId::ExpandFull,
    ),
    (
        Some(PanelPlacement::Window),
        "Window",
        "Open in new window",
        IconId::NewWindow,
    ),
];

/// What the switcher drew and which entry was clicked.
#[derive(Debug, Default)]
pub struct SwitcherOutput {
    pub clicked: Option<PlacementChoice>,
    pub rects: Vec<(PlacementChoice, Rect)>,
}

#[derive(Debug, Clone, Copy)]
#[must_use]
pub struct PlacementSwitcher<'a> {
    pub allowed: &'a [PanelPlacement],
    pub selected: PlacementChoice,
    /// Offer "Off" as well.
    pub off: bool,
    /// Icon and label rather than icon only.
    pub labelled: bool,
}

impl PlacementSwitcher<'_> {
    /// The entries offered; a window only where the host can open one.
    fn entries(
        self,
        ui: &Ui,
    ) -> impl DoubleEndedIterator<Item = (PlacementChoice, &'static str, &'static str, IconId)>
    {
        let windows = !ui.ctx().embed_viewports();
        ENTRIES
            .into_iter()
            .filter(move |(choice, ..)| match choice {
                None => self.off,
                Some(PanelPlacement::Window) if !windows => false,
                Some(placement) => self.allowed.contains(placement),
            })
    }

    /// Width the switcher takes in a row.
    #[must_use]
    pub fn width(self, ui: &Ui) -> f32 {
        let spacing = ui.spacing().item_spacing.x;
        let font = TextStyle::Button.resolve(ui.style());
        self.entries(ui)
            .map(|(_, label, ..)| {
                if self.labelled {
                    let text = ui.painter().layout_no_wrap(
                        label.to_owned(),
                        font.clone(),
                        egui::Color32::WHITE,
                    );
                    text.size().x + 28.0 + spacing
                } else {
                    24.0 + spacing
                }
            })
            .sum()
    }

    /// Draw into the current row, reading left to right in either layout direction.
    pub fn show(self, ui: &mut Ui, theme: &UiTheme) -> SwitcherOutput {
        let mut entries: Vec<_> = self.entries(ui).collect();
        if ui.layout().prefer_right_to_left() {
            entries.reverse();
        }
        let mut output = SwitcherOutput::default();
        for (choice, label, tooltip, icon) in entries {
            let mut button = UiButton::new().icon(icon).selected(choice == self.selected);
            button = if self.labelled {
                button.label(label)
            } else {
                button.tooltip(tooltip)
            };
            // "Window" alone does not say that it is another system window.
            if choice == Some(PanelPlacement::Window) {
                button = button.tooltip(tooltip);
            }
            let response = button.show(ui, theme);
            if response.clicked() {
                output.clicked = Some(choice);
            }
            output.rects.push((choice, response.rect));
        }
        output
    }
}
