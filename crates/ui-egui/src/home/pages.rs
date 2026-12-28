// SPDX-License-Identifier: GPL-3.0-or-later
//! Dedicated Home gallery subpages (`Recents`, `Examples`) and shared multi-column
//! flex preview grids for `Start`.

use crate::app::types::RecentDocEntry;
use crate::app::{AppView, LunarSchemUi, RecentKind, ShellLayoutSnapshot};
use crate::components::search_box::SearchBox;
use crate::components::segmented::Segmented;
use crate::home::samples::{
    BuiltinSample, SampleCategory, SampleDomain, SampleLevel, builtin_samples,
};
use crate::home::thumbs::{CardAction, PreviewCardSpec, RecentFlags, render_preview_card_grid};
use crate::style::icons::{IconId, icon_label_button};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, page_heading, section_heading};

/// Render a responsive multi-column flex grid of [`BuiltinSample`] cards (shared by `Start` & `Examples`).
pub(crate) fn render_sample_card_grid(
    ui_state: &mut LunarSchemUi,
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
            let mut meta = format!("{} · {}", sample.level.label(), sample.analysis_tag);
            if sample.requires_pdk.is_some() {
                meta.push_str(" · Opt-in");
            }
            PreviewCardSpec {
                reg_id: format!("home.sample.{}", sample.id),
                title: sample.title,
                subtitle: sample.subtitle,
                meta,
                glyph: if matches!(sample.category, SampleCategory::Symbol) {
                    IconId::EditSymbol
                } else {
                    IconId::Net
                },
                scene: Some(scene),
                hover_text: Some(sample.doc_name),
                recent: None,
            }
        })
        .collect();

    if let Some((idx, _)) = render_preview_card_grid(ui, theme, palette, layout, &specs)
        && let Some(&sample) = samples.get(idx)
    {
        if let Some(pack_id) = sample.requires_pdk
            && !ui_state.is_pdk_pack_installed(pack_id)
        {
            ui_state.pending_pdk_sample = Some(sample.id);
        } else {
            ui_state.open_sample(sample);
        }
    }
}

/// Render a responsive multi-column flex grid of [`RecentDocEntry`] preview cards
/// (shared by `Start` top-N recents and the dedicated `Recents` page).
pub(crate) fn render_recent_card_grid(
    ui_state: &mut LunarSchemUi,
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

    let now = (ui_state.clock)();
    let folders: Vec<String> = entries.iter().map(|(_, e)| folder_of(&e.id)).collect();
    let specs: Vec<PreviewCardSpec<'_>> = entries
        .iter()
        .zip(scenes)
        .zip(&folders)
        .map(|(((orig_idx, entry), scene), folder)| {
            let kind = RecentKind::of(&entry.name);
            let ext = file_ext_badge(&entry.name);
            let is_open = open_titles.iter().any(|t| t == &entry.name);
            let subtitle = if entry.in_browser {
                "Saved in this browser"
            } else if !folder.is_empty() {
                folder.as_str()
            } else {
                match kind {
                    RecentKind::Symbol => "Recent symbol",
                    RecentKind::Schematic => "Recent schematic",
                    RecentKind::Layout => "Recent layout",
                    RecentKind::Waveform => "Recent waveforms",
                }
            };
            let mut meta = ext.to_owned();
            if let Some(age) = opened_ago(entry.opened_at, now) {
                meta.push_str(" · ");
                meta.push_str(&age);
            }
            if is_open {
                meta.push_str(" · Open tab");
            }
            PreviewCardSpec {
                reg_id: format!("home.recent.{orig_idx}"),
                title: entry.name.as_str(),
                subtitle,
                meta,
                glyph: match kind {
                    RecentKind::Symbol => IconId::EditSymbol,
                    RecentKind::Schematic => IconId::Net,
                    RecentKind::Layout => IconId::LunarLayout,
                    RecentKind::Waveform => IconId::LunarWave,
                },
                scene,
                hover_text: (entry.id != entry.name).then_some(entry.id.as_str()),
                recent: Some(RecentFlags {
                    pinned: entry.pinned,
                    missing: entry.missing,
                    in_browser: entry.in_browser,
                }),
            }
        })
        .collect();

    let Some((clicked, action)) = render_preview_card_grid(ui, theme, palette, layout, &specs)
    else {
        return;
    };
    let Some((_, entry)) = entries.get(clicked) else {
        return;
    };
    match action {
        CardAction::Open => ui_state.request_open_recent(entry.id.clone()),
        CardAction::TogglePin => ui_state.pin_recent(&entry.id, !entry.pinned),
        CardAction::Remove => ui_state.remove_recent_or_ask(&entry.id),
    }
}

/// The folder part of a recent file's path, or empty for a bare name or a storage id.
pub(crate) fn folder_of(id: &str) -> String {
    match id.rfind(['/', '\\']) {
        Some(0) => "/".to_owned(),
        Some(cut) => id[..cut].to_owned(),
        None => String::new(),
    }
}

/// "5 min ago", "3 h ago", "2 days ago"; `None` when the time is unknown.
pub(crate) fn opened_ago(opened_at: u64, now: u64) -> Option<String> {
    if opened_at == 0 || now == 0 {
        return None;
    }
    let secs = now.saturating_sub(opened_at);
    Some(match secs {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        86_400..172_800 => "yesterday".to_owned(),
        _ => format!("{} days ago", secs / 86_400),
    })
}

/// Dedicated searchable `Recents` page using the shared multi-column [`PreviewCard`] grid.
pub(crate) fn show_home_recents(
    ui_state: &mut LunarSchemUi,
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
        SearchBox::new(&mut ui_state.home_ui.recents_query)
            .hint("Filter recent schematics & symbols...")
            .width(search_w)
            .show(ui, theme);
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
                "Create a blank schematic or open an existing .sch / .lsch / .sym / .lsym file to populate Recents.",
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
        .recents_in_display_order()
        .into_iter()
        .filter(|(_, entry)| {
            query.is_empty()
                || entry.name.to_ascii_lowercase().contains(&query)
                || entry.id.to_ascii_lowercase().contains(&query)
        })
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
    ui_state: &mut LunarSchemUi,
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
        SearchBox::new(&mut ui_state.home_ui.examples_query)
            .hint("Search examples...")
            .width(search_w)
            .show(ui, theme);
        let level_opts = [
            (None, "All Levels"),
            (Some(SampleLevel::Basic), SampleLevel::Basic.label()),
            (
                Some(SampleLevel::Intermediate),
                SampleLevel::Intermediate.label(),
            ),
            (Some(SampleLevel::Advanced), SampleLevel::Advanced.label()),
        ];
        let level_pick = Segmented::new(Some(ui_state.home_ui.examples_level))
            .options(level_opts)
            .show(ui, theme);
        for (level, resp) in &level_pick.options {
            let slug = match level {
                None => "all",
                Some(SampleLevel::Basic) => "basic",
                Some(SampleLevel::Intermediate) => "intermediate",
                Some(SampleLevel::Advanced) => "advanced",
            };
            layout.register_rect(format!("home.examples.level.{slug}"), resp.rect);
        }
        if let Some(level) = level_pick.picked {
            ui_state.home_ui.examples_level = level;
        }
    });
    ui.add_space(6.0);
    let mut domain_opts: Vec<(Option<SampleDomain>, &str)> = vec![(None, "All Domains")];
    for domain in SampleDomain::all() {
        domain_opts.push((Some(domain), domain.label()));
    }
    let domain_pick = Segmented::new(Some(ui_state.home_ui.examples_domain))
        .options(domain_opts)
        .show(ui, theme);
    for (domain, resp) in &domain_pick.options {
        let slug = match domain {
            None => "all",
            Some(SampleDomain::Analog) => "analog",
            Some(SampleDomain::Ic) => "ic",
            Some(SampleDomain::Digital) => "digital",
            Some(SampleDomain::MixedSignal) => "mixed_signal",
            Some(SampleDomain::Symbol) => "symbol",
        };
        layout.register_rect(format!("home.examples.domain.{slug}"), resp.rect);
    }
    if let Some(domain) = domain_pick.picked {
        ui_state.home_ui.examples_domain = domain;
    }
    ui.add_space(10.0);

    let query = ui_state.home_ui.examples_query.trim().to_ascii_lowercase();
    let level_filter = ui_state.home_ui.examples_level;
    let domain_filter = ui_state.home_ui.examples_domain;
    let matches: Vec<&'static BuiltinSample> = builtin_samples()
        .iter()
        .filter(|s| {
            level_filter.is_none_or(|lvl| s.level == lvl)
                && domain_filter.is_none_or(|dom| s.domain == dom)
                && (query.is_empty()
                    || s.title.to_ascii_lowercase().contains(&query)
                    || s.subtitle.to_ascii_lowercase().contains(&query)
                    || s.doc_name.to_ascii_lowercase().contains(&query)
                    || s.analysis_tag.to_ascii_lowercase().contains(&query)
                    || s.level.label().to_ascii_lowercase().contains(&query)
                    || s.domain.label().to_ascii_lowercase().contains(&query))
        })
        .collect();

    render_sample_card_grid(ui_state, ui, theme, layout, &matches);
}

pub(crate) fn file_ext_badge(name: &str) -> &'static str {
    let lower = name.trim().to_ascii_lowercase();
    if lower.ends_with(".lsch") {
        ".lsch"
    } else if lower.ends_with(".lsym") {
        ".lsym"
    } else if lower.ends_with(".fsch") {
        ".fsch"
    } else if lower.ends_with(".fsym") {
        ".fsym"
    } else if lower.ends_with(".sym") {
        ".sym"
    } else if lower.ends_with(".sch") {
        ".sch"
    } else if lower.ends_with(".gds.gz") {
        ".gds.gz"
    } else if let Some(ext) = [".gds", ".mag", ".def", ".lef", ".raw", ".vcd", ".fst"]
        .into_iter()
        .find(|e| lower.ends_with(e))
    {
        ext
    } else {
        "Design"
    }
}
