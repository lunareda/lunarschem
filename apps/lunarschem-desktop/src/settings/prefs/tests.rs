// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `settings::prefs`.

use super::*;
use lunarschem_ui_egui::PanelPlacement;
use std::env;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn round_trips_preferences_and_recovers_safely_from_corrupt_json() -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = env::temp_dir().join(format!("lunarschem_prefs_test_{nanos}"));
    let path = dir.join("prefs.json");

    let mut ui = LunarSchemUi::new();
    ui.set_theme(UiThemeId::Solarized);
    ui.set_palette_slug("paper");
    ui.set_ui_font(UiFontFamily::IbmPlexSans);
    ui.set_code_font(CodeFontFamily::Hack);
    ui.set_ui_font_size(15.0);
    ui.set_code_font_size(16.0);
    ui.set_show_ai_features(true);
    ui.docs.set_address("http://127.0.0.1:4321/docs/")?;

    let captured = DesktopPreferences::from_ui(&ui);
    captured.save_to_path(&path)?;

    let loaded = DesktopPreferences::load_from_path(&path)
        .ok_or_else(|| "expected saved preferences to reload".to_owned())?;
    let mut ui2 = LunarSchemUi::new();
    loaded.apply_to_ui(&mut ui2);
    assert_eq!(ui2.theme_id, UiThemeId::Solarized);
    assert_eq!(ui2.typography.ui_font, UiFontFamily::IbmPlexSans);
    assert_eq!(ui2.typography.code_font, CodeFontFamily::Hack);
    assert!((ui2.typography.ui_size - 15.0).abs() < 1e-4);
    assert!((ui2.typography.code_size - 16.0).abs() < 1e-4);
    assert!(ui2.show_ai_features);
    assert_eq!(ui2.docs.address(), "http://127.0.0.1:4321/docs");

    fs::write(&path, b"{not valid json").map_err(|e| e.to_string())?;
    assert!(DesktopPreferences::load_from_path(&path).is_none());

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn an_old_file_without_a_layout_keeps_every_other_preference() -> Result<(), String> {
    let old = json!({
        "schema_version": 1,
        "theme": "solarized",
        "palette": "paper",
        "scroll_zooms": false,
        "ui_font_size": 15.0,
    });
    let loaded = DesktopPreferences::from_json_value(&old).ok_or("old file")?;
    assert_eq!(loaded.layout, None);
    assert_eq!(loaded.palette, "paper");
    assert!(!loaded.scroll_zooms);

    let mut ui = LunarSchemUi::new();
    loaded.apply_to_ui(&mut ui);
    assert_eq!(ui.theme_id, UiThemeId::Solarized);
    assert!(!ui.navigation.scroll_zooms);
    assert!((ui.typography.ui_size - 15.0).abs() < 1e-4);
    // Without a stored layout the panels are as a new app has them.
    assert_eq!(ui.saved_layout(), LunarSchemUi::new().saved_layout());
    Ok(())
}

#[test]
fn old_theme_and_palette_names_open_the_intended_choice() -> Result<(), String> {
    // `lunar_dark` and `dark_ic` were written for everyone who kept the old
    // defaults: they open the new default, with the canvas following it.
    let old = json!({ "theme": "lunar_dark", "palette": "dark_ic" });
    let mut ui = LunarSchemUi::new();
    DesktopPreferences::from_json_value(&old)
        .ok_or("old defaults")?
        .apply_to_ui(&mut ui);
    assert_eq!(ui.theme_id, UiThemeId::LunarSchemDark);
    assert!(ui.canvas_follows_theme());
    ui.set_theme(UiThemeId::Solarized);
    assert_eq!(ui.palette_preset.as_str(), "solarized");

    // A palette someone picked stays fixed when the theme changes.
    let picked = json!({ "theme": "lunar_blue", "palette": "paper" });
    let mut ui = LunarSchemUi::new();
    DesktopPreferences::from_json_value(&picked)
        .ok_or("picked palette")?
        .apply_to_ui(&mut ui);
    assert_eq!(ui.theme_id, UiThemeId::LunarBlue);
    ui.set_theme(UiThemeId::Gruvbox);
    assert_eq!(ui.palette_preset.as_str(), "paper");
    assert_eq!(DesktopPreferences::from_ui(&ui).palette, "paper");
    Ok(())
}

#[test]
fn old_font_defaults_move_forward_once_and_other_sizes_are_clamped() -> Result<(), String> {
    let old = json!({ "ui_font": "inter", "ui_font_size": 14.0 });
    let mut ui = LunarSchemUi::new();
    DesktopPreferences::from_json_value(&old)
        .ok_or("old defaults")?
        .apply_to_ui(&mut ui);
    assert_eq!(ui.typography.ui_font, UiFontFamily::ClassicEgui);
    assert!((ui.typography.ui_size - 13.0).abs() < f32::EPSILON);

    let large = json!({ "ui_font": "ibm_plex_sans", "ui_font_size": 15.0 });
    let mut ui = LunarSchemUi::new();
    DesktopPreferences::from_json_value(&large)
        .ok_or("large")?
        .apply_to_ui(&mut ui);
    assert_eq!(ui.typography.ui_font, UiFontFamily::IbmPlexSans);
    assert!((ui.typography.ui_size - 15.0).abs() < f32::EPSILON);

    // Saved again, the file carries the version, so a later 14 pt choice stays 14.
    ui.set_ui_font_size(14.0);
    ui.set_ui_font(UiFontFamily::Inter);
    let saved = DesktopPreferences::from_ui(&ui).to_json_value();
    let mut again = LunarSchemUi::new();
    DesktopPreferences::from_json_value(&saved)
        .ok_or("saved")?
        .apply_to_ui(&mut again);
    assert_eq!(again.typography.ui_font, UiFontFamily::Inter);
    assert!((again.typography.ui_size - 14.0).abs() < f32::EPSILON);
    Ok(())
}

#[test]
fn a_damaged_layout_keeps_every_other_preference() -> Result<(), String> {
    let damaged = [
        json!({ "version": 1, "panels": [{ "panel": 3 }, "junk"], "active": 5 }),
        json!({ "version": 1, "panels": "many", "dock_size": "wide" }),
        json!({ "version": 1, "panels": [{ "panel": "erc", "pos": "x", "size": {} }] }),
        json!([1, 2]),
    ];
    for layout in damaged {
        let file = json!({
            "theme": "solarized",
            "ui_font_size": 15.0,
            "scroll_zooms": false,
            "layout": layout.clone(),
        });
        let loaded = DesktopPreferences::from_json_value(&file).ok_or("damaged layout")?;
        assert!(loaded.layout.is_some(), "{layout}: a layout is read");
        let mut ui = LunarSchemUi::new();
        loaded.apply_to_ui(&mut ui);
        assert_eq!(ui.theme_id, UiThemeId::Solarized, "{layout}");
        assert!(!ui.navigation.scroll_zooms, "{layout}");
        assert!((ui.typography.ui_size - 15.0).abs() < 1e-4, "{layout}");
    }

    // The other way round: bad values beside a good layout.
    let file = json!({
        "theme": 5,
        "ui_font_size": "big",
        "palette": 7,
        "layout": { "version": 1,
            "panels": [{ "panel": "erc", "open": true, "placement": "right" }] },
    });
    let loaded = DesktopPreferences::from_json_value(&file).ok_or("bad preferences")?;
    let mut ui = LunarSchemUi::new();
    loaded.apply_to_ui(&mut ui);
    assert!(ui.panels.erc.open);
    assert_eq!(ui.panels.erc.placement, PanelPlacement::DockRight);
    Ok(())
}

#[test]
fn a_damaged_recent_list_loads_the_entries_that_are_valid() -> Result<(), String> {
    let file = json!({
        "theme": "solarized",
        "recent": [
            { "id": "/designs/amp.lsch", "name": "amp.lsch", "opened_at": 1_700_000_000, "pinned": true },
            "junk",
            { "name": "no_id.lsch" },
            { "id": "/designs/old.sch", "name": "old.sch" },
        ],
    });
    let loaded = DesktopPreferences::from_json_value(&file).ok_or("damaged recents")?;
    let mut ui = LunarSchemUi::new();
    loaded.apply_to_ui(&mut ui);
    let ids: Vec<&str> = ui.recent_docs.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["/designs/amp.lsch", "/designs/old.sch"]);
    assert!(ui.recent_docs[0].pinned);
    assert_eq!(ui.recent_docs[1].opened_at, 0, "an old entry has no time");
    assert_eq!(ui.theme_id, UiThemeId::Solarized, "the rest still loads");
    Ok(())
}

#[test]
fn ai_providers_and_their_chat_switches_are_kept_between_launches() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    ui.set_show_ai_features(true);
    let id = ui.add_ai_endpoint();
    if let Some(provider) = ui.assistant.settings.provider_mut(&id) {
        provider.models = vec!["small".to_owned(), "large".to_owned()];
        "large".clone_into(&mut provider.model);
    }
    let second = ui.add_ai_endpoint();
    ui.set_ai_provider_in_chat(&second, false);
    ui.assistant.settings.compact = true;
    assert!(ui.select_ai_provider(&id));

    let text = DesktopPreferences::from_ui(&ui).to_json_value();
    let loaded = DesktopPreferences::from_json_value(&text).ok_or("saved file")?;
    let mut ui2 = LunarSchemUi::new();
    loaded.apply_to_ui(&mut ui2);
    let settings = &ui2.assistant.settings;
    assert_eq!(settings.providers.len(), 2);
    assert_eq!(settings.active.as_deref(), Some(id.as_str()));
    assert!(settings.compact);
    assert!(!settings.provider(&second).ok_or("second")?.show_in_chat);
    assert_eq!(ui2.assistant.session.config.model, "large");

    // A file from before this setting opens with an empty list.
    let old = json!({ "schema_version": 1, "ai": "not a list" });
    let loaded = DesktopPreferences::from_json_value(&old).ok_or("old file")?;
    assert!(loaded.ai.providers.is_empty());
    Ok(())
}

#[test]
fn recent_and_trusted_workspaces_and_tool_paths_are_kept() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let prefs = &mut ui.workspace_ui.prefs;
    prefs.recent = vec!["/work/amp".to_owned(), "/work/adc".to_owned()];
    prefs.reopen_last = true;
    prefs
        .trusted
        .insert("/work/amp".to_owned(), "abc123".to_owned());
    prefs
        .tool_overrides
        .insert("ngspice".to_owned(), "/opt/ngspice/bin/ngspice".to_owned());

    let text = DesktopPreferences::from_ui(&ui).to_json_value();
    let loaded = DesktopPreferences::from_json_value(&text).ok_or("saved file")?;
    let mut ui2 = LunarSchemUi::new();
    loaded.apply_to_ui(&mut ui2);
    assert_eq!(ui2.workspace_ui.prefs, ui.workspace_ui.prefs);

    // A damaged entry costs only the workspace list.
    let mut damaged = text.clone();
    damaged["workspaces"] = json!("not an object");
    damaged["theme"] = text["theme"].clone();
    let loaded = DesktopPreferences::from_json_value(&damaged).ok_or("damaged file")?;
    assert!(loaded.workspaces.recent.is_empty());
    Ok(())
}
