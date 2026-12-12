// SPDX-License-Identifier: GPL-3.0-or-later
//! Dedicated Home gallery subpages (`Recents`, `Examples`) and shared multi-column
//! flex preview grids for `Start`.

use crate::app::types::RecentDocEntry;
use crate::app::{AppView, FerroSchemUi, ShellLayoutSnapshot};
use crate::home::samples::{BuiltinSample, SampleCategory, builtin_samples};
use crate::home::thumbs::{ExampleFilter, PreviewCardSpec, render_preview_card_grid};
use crate::style::icons::{IconId, icon_label_button};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, page_heading, section_heading};

/// Render a responsive multi-column flex grid of [`BuiltinSample`] cards (shared by `Start` & `Examples`).
pub(crate) fn render_sample_card_grid(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    samples: &[&'static BuiltinSample],
) {
    if samples.is_empty() {
        theme.card_frame().show(ui, |ui| {
            ui.label(section_heading("No matching examples", theme));
            ui.label(muted_caption(
                "Try clearing your search query or switching the category filter.",
                theme,
            ));
        });
        return;
    }

    let palette = ui_state.palette_preset;
    let specs: Vec<PreviewCardSpec<'_>> = samples
        .iter()
        .map(|sample| {
            let scene = ui_state.home_ui.sample_scene(sample, palette);
            PreviewCardSpec {
                reg_id: format!("home.sample.{}", sample.id),
                title: sample.title,
                subtitle: sample.subtitle,
                meta: sample.analysis_tag.to_owned(),
                is_symbol: matches!(sample.category, SampleCategory::Symbol),
                scene: Some(scene),
                hover_text: Some(sample.doc_name),
            }
        })
        .collect();

    if let Some(idx) = render_preview_card_grid(ui, theme, palette, layout, &specs)
        && let Some(&sample) = samples.get(idx)
    {
        ui_state.open_sample_safely(sample);
        ui_state.view = AppView::Workspace;
    }
}

/// Render a responsive multi-column flex grid of [`RecentDocEntry`] preview cards
/// (shared by `Start` top-N recents and the dedicated `Recents` page).
pub(crate) fn render_recent_card_grid(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    entries: &[(usize, RecentDocEntry)],
) {
    if entries.is_empty() {
        return;
    }

    let palette = ui_state.palette_preset;
    let open_titles: Vec<String> = ui_state
        .tab_summaries()
        .into_iter()
        .map(|t| t.title)
        .collect();

    let scenes: Vec<_> = entries
        .iter()
        .map(|(_, entry)| {
            ui_state.home_ui.recent_scene(
                entry,
                &ui_state.session,
                &ui_state.tabs,
                ui_state.source_path.as_deref(),
                palette,
            )
        })
        .collect();

    let specs: Vec<PreviewCardSpec<'_>> = entries
        .iter()
        .zip(scenes)
        .map(|((orig_idx, entry), scene)| {
            let is_symbol = is_symbol_filename(&entry.name);
            let ext = file_ext_badge(&entry.name);
            let is_open = open_titles.iter().any(|t| t == &entry.name);
            let subtitle = if entry.id != entry.name {
                entry.id.as_str()
            } else if is_symbol {
                "Recent symbol"
            } else {
                "Recent schematic"
            };
            let meta = if is_open {
                format!("{ext} · Open tab")
            } else {
                ext.to_owned()
            };
            PreviewCardSpec {
                reg_id: format!("home.recent.{orig_idx}"),
                title: entry.name.as_str(),
                subtitle,
                meta,
                is_symbol,
                scene,
                hover_text: (entry.id != entry.name).then_some(entry.id.as_str()),
            }
        })
        .collect();

    if let Some(clicked) = render_preview_card_grid(ui, theme, palette, layout, &specs)
        && let Some((_, entry)) = entries.get(clicked)
    {
        ui_state.request_open_recent(entry.id.clone());
    }
}

/// Dedicated searchable `Recents` page using the shared multi-column [`PreviewCard`] grid.
pub(crate) fn show_home_recents(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.label(page_heading("Recent Files", theme));
    ui.label(muted_caption(
        "Re-open designs from disk, browser storage, or recent built-in sessions.",
        theme,
    ));
    ui.add_space(10.0);

    ui.horizontal_wrapped(|ui| {
        let search_w = (ui.available_width() - 120.0).clamp(160.0, 360.0);
        ui.add(
            egui::TextEdit::singleline(&mut ui_state.home_ui.recents_query)
                .desired_width(search_w)
                .hint_text("Filter recent schematics & symbols..."),
        );
        if !ui_state.home_ui.recents_query.is_empty() && ui.button("Clear").clicked() {
            ui_state.home_ui.recents_query.clear();
        }
        ui.label(muted_caption(
            format!("{} item(s)", ui_state.recent_docs.len()),
            theme,
        ));
    });
    ui.add_space(10.0);

    if ui_state.recent_docs.is_empty() {
        theme.card_frame().show(ui, |ui| {
            ui.label(section_heading("No recent files yet", theme));
            ui.label(muted_caption(
                "Create a blank schematic or open an existing .sch / .fsch / .sym / .fsym file to populate Recents.",
                theme,
            ));
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if icon_label_button(
                    ui,
                    IconId::Plus,
                    "New Schematic",
                    false,
                    theme.text_primary,
                )
                .clicked()
                {
                    ui_state.open_new_tab();
                    ui_state.view = AppView::Workspace;
                }
                if icon_label_button(ui, IconId::Upload, "Open File...", false, theme.text_primary)
                    .clicked()
                {
                    ui_state.request_open_file();
                }
            });
        });
        return;
    }

    let query = ui_state.home_ui.recents_query.trim().to_ascii_lowercase();
    let filtered: Vec<(usize, RecentDocEntry)> = ui_state
        .recent_docs
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            query.is_empty()
                || entry.name.to_ascii_lowercase().contains(&query)
                || entry.id.to_ascii_lowercase().contains(&query)
        })
        .map(|(idx, entry)| (idx, entry.clone()))
        .collect();

    if filtered.is_empty() {
        theme.card_frame().show(ui, |ui| {
            ui.label(section_heading("No matching recent files", theme));
            ui.label(muted_caption(
                "No recent entries match your current filter.",
                theme,
            ));
        });
        return;
    }

    render_recent_card_grid(ui_state, ui, theme, layout, &filtered);
}

/// Dedicated searchable & filterable `Examples` gallery page.
pub(crate) fn show_home_examples(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.label(page_heading("Curated Examples", theme));
    ui.label(muted_caption(
        "Built-in self-contained schematics and symbols ready to edit, netlist, and simulate offline.",
        theme,
    ));
    ui.add_space(10.0);

    ui.horizontal_wrapped(|ui| {
        let search_w = (ui.available_width() - 260.0).clamp(160.0, 320.0);
        ui.add(
            egui::TextEdit::singleline(&mut ui_state.home_ui.examples_query)
                .desired_width(search_w)
                .hint_text("Search examples..."),
        );
        if !ui_state.home_ui.examples_query.is_empty() && ui.button("Clear").clicked() {
            ui_state.home_ui.examples_query.clear();
        }
        for filter in ExampleFilter::all() {
            if ui
                .selectable_label(ui_state.home_ui.examples_filter == filter, filter.label())
                .clicked()
            {
                ui_state.home_ui.examples_filter = filter;
            }
        }
    });
    ui.add_space(10.0);

    let query = ui_state.home_ui.examples_query.trim().to_ascii_lowercase();
    let filter = ui_state.home_ui.examples_filter;
    let matches: Vec<&'static BuiltinSample> = builtin_samples()
        .iter()
        .filter(|s| {
            filter.matches(s.category)
                && (query.is_empty()
                    || s.title.to_ascii_lowercase().contains(&query)
                    || s.subtitle.to_ascii_lowercase().contains(&query)
                    || s.doc_name.to_ascii_lowercase().contains(&query)
                    || s.analysis_tag.to_ascii_lowercase().contains(&query))
        })
        .collect();

    render_sample_card_grid(ui_state, ui, theme, layout, &matches);
}

pub(crate) fn is_symbol_filename(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.ends_with(".fsym") || lower.ends_with(".sym")
}

pub(crate) fn file_ext_badge(name: &str) -> &'static str {
    let lower = name.trim().to_ascii_lowercase();
    if lower.ends_with(".fsch") {
        ".fsch"
    } else if lower.ends_with(".fsym") {
        ".fsym"
    } else if lower.ends_with(".sym") {
        ".sym"
    } else if lower.ends_with(".sch") {
        ".sch"
    } else {
        "Design"
    }
}
