// SPDX-License-Identifier: GPL-3.0-or-later
//! Home > About LunarSchem: version, the legal notices GPLv3 section 5(d)
//! asks an interactive program to show, the licence, the third-party
//! licences and the privacy notice.
//!
//! The texts are compiled in, so they read the same on the desktop, the web
//! and a phone, offline too. `THIRD-PARTY.txt` comes from
//! `cargo xtask third-party`.

use std::sync::OnceLock;

use egui::Ui;

use crate::app::LunarSchemUi;
use crate::app::docs::DocsPage;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::code_view::CodeView;
use crate::components::search_box::SearchBox;
use crate::components::section::Section;
use crate::home::status::muted_tag;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, page_heading, panel_title, small_mono_font_id};

const LICENSE: &str = include_str!("../../../../LICENSE");
const PRIVACY: &str = include_str!("../../../../PRIVACY.md");
const THIRD_PARTY: &str = include_str!("../../assets/licenses/THIRD-PARTY.txt");

const WEBSITE: &str = "https://lunareda.org";
const SOURCE: &str = "https://github.com/lunareda/lunarschem";
const ISSUES: &str = "https://github.com/lunareda/lunarschem/issues";

/// One entry of the third-party file: a heading and the text under it.
struct Entry {
    title: &'static str,
    body: String,
}

/// What the About page keeps between frames.
#[derive(Debug, Default)]
pub struct AboutState {
    licence_open: bool,
    third_party_open: bool,
    privacy_open: bool,
    query: String,
    /// The third-party entry shown in full.
    entry_open: Option<usize>,
}

pub(crate) fn show_home_about(ui_state: &mut LunarSchemUi, ui: &mut Ui, theme: &UiTheme) {
    let runtime = ui_state.env_status.runtime.label();
    let docs = ui_state.docs.url(DocsPage::Home);
    let state = &mut ui_state.home_ui.about;
    ui.label(page_heading("About LunarSchem", theme));
    ui.label(muted_caption(
        "Schematic capture, simulation and layout checks for chip and board design.",
        theme,
    ));
    ui.add_space(10.0);

    let width = (ui.available_width().min(880.0) - 22.0).max(180.0);
    theme.card_frame().show(ui, |ui| {
        ui.set_width(width);
        ui.horizontal_wrapped(|ui| {
            ui.label(panel_title(
                format!("LunarSchem {}", env!("CARGO_PKG_VERSION")),
                theme,
            ));
            muted_tag(ui, "GPL-3.0-or-later", theme);
            muted_tag(ui, runtime, theme);
        });
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                "Draws schematics and symbols, opens and saves xschem files, writes SPICE, \
                 Verilog and VHDL netlists, runs ngspice and digital simulations, shows \
                 waveforms in LunarWave, views layouts in LunarLayout and runs DRC, LVS and \
                 extraction on them, and can be driven by scripts and AI agents.",
            )
            .wrap(),
        );
        ui.add_space(6.0);
        ui.label(muted_caption(
            "Copyright (C) 2026 LunarEDA Contributors",
            theme,
        ));
        ui.add(
            egui::Label::new(muted_caption(
                "LunarSchem is free software: you can redistribute it and change it under \
                 the terms of the GNU General Public License, version 3 or later. It comes \
                 with ABSOLUTELY NO WARRANTY. Check designs, netlists and simulation \
                 results before you build anything from them.",
                theme,
            ))
            .wrap(),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (label, url) in [
                ("Documentation", docs.as_str()),
                ("Website", WEBSITE),
                ("Source Code", SOURCE),
                ("Report a Problem", ISSUES),
            ] {
                let resp = UiButton::new()
                    .label(label)
                    .variant(ButtonVariant::Secondary)
                    .tooltip(url)
                    .show(ui, theme);
                if resp.clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            }
        });
    });
    ui.add_space(10.0);

    theme.card_frame().show(ui, |ui| {
        ui.set_width(width);
        Section::new("Licence", &mut state.licence_open).show(
            ui,
            theme,
            |_| {},
            |ui| {
                ui.label(muted_caption(
                    "GNU General Public License, version 3. The full text:",
                    theme,
                ));
                CodeView::new("about_licence", small_mono_font_id(ui))
                    .height(360.0)
                    .wrap(true)
                    .show_read_only(ui, theme, LICENSE, None);
            },
        );
        ui.add_space(4.0);
        let entries = entries();
        Section::new("Third-Party Software", &mut state.third_party_open)
            .count(entries.len())
            .show(
                ui,
                theme,
                |_| {},
                |ui| third_party(ui, theme, entries, &mut state.query, &mut state.entry_open),
            );
        ui.add_space(4.0);
        Section::new("Privacy", &mut state.privacy_open).show(
            ui,
            theme,
            |_| {},
            |ui| {
                let body = PRIVACY
                    .lines()
                    .filter(|l| !l.starts_with("<!--") && !l.starts_with("# "))
                    .collect::<Vec<_>>()
                    .join("\n");
                crate::assistant::markdown::show(ui, &body, theme, false, ui.available_width());
            },
        );
    });
}

fn third_party(
    ui: &mut Ui,
    theme: &UiTheme,
    entries: &[Entry],
    query: &mut String,
    entry_open: &mut Option<usize>,
) {
    ui.label(muted_caption(
        "LunarSchem is built with this open-source software, each part under its own \
         licence. Pick one to read its licence.",
        theme,
    ));
    ui.add_space(4.0);
    let search_w = ui.available_width().clamp(160.0, 320.0);
    SearchBox::new(query)
        .hint("Filter by name")
        .width(search_w)
        .show(ui, theme);
    ui.add_space(4.0);
    let needle = query.trim().to_lowercase();
    for (index, entry) in entries.iter().enumerate() {
        if !needle.is_empty() && !entry.title.to_lowercase().contains(&needle) {
            continue;
        }
        let open = *entry_open == Some(index);
        let resp = UiButton::new()
            .label(entry.title)
            .selected(open)
            .show(ui, theme);
        if resp.clicked() {
            *entry_open = if open { None } else { Some(index) };
        }
        if open {
            CodeView::new(("about_third_party", index), small_mono_font_id(ui))
                .height(320.0)
                .wrap(true)
                .show_read_only(ui, theme, &entry.body, None);
            ui.add_space(4.0);
        }
    }
}

/// The third-party file split at its `== title` lines. Group headings (a
/// line underlined with dashes) are left out.
fn entries() -> &'static [Entry] {
    static ENTRIES: OnceLock<Vec<Entry>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        let lines: Vec<&str> = THIRD_PARTY.lines().collect();
        let mut entries: Vec<Entry> = Vec::new();
        let mut index = 0;
        while let Some(line) = lines.get(index) {
            let underlined = lines
                .get(index + 1)
                .is_some_and(|next| !next.is_empty() && next.chars().all(|c| c == '-' || c == '='));
            if underlined {
                index += 2;
                continue;
            }
            if let Some(title) = line.strip_prefix("== ") {
                entries.push(Entry {
                    title,
                    body: String::new(),
                });
            } else if let Some(entry) = entries.last_mut() {
                entry.body.push_str(line);
                entry.body.push('\n');
            }
            index += 1;
        }
        for entry in &mut entries {
            entry.body = entry.body.trim().to_owned();
        }
        entries
    })
}

#[cfg(test)]
mod tests {
    use super::entries;

    /// The licence notices ship with the app: every bundled library and
    /// asset has an entry with its licence (a missing or mangled file would
    /// leave the About page without them).
    #[test]
    fn third_party_notices_are_complete() {
        let entries = entries();
        assert!(entries.len() > 100, "{} entries", entries.len());
        for name in ["egui ", "ngspice", "Lucide", "MIT"] {
            assert!(
                entries.iter().any(|e| e.title.starts_with(name)),
                "no entry for {name}"
            );
        }
        for entry in entries {
            assert!(!entry.body.is_empty(), "{} has no text", entry.title);
        }
    }
}
