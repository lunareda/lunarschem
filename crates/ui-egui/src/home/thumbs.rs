// SPDX-License-Identifier: GPL-3.0-or-later
//! Cached `L1 render` (`Scene2d` + `Camera2d`) thumbnails, Home filter state,
//! and the shared clickable `PreviewCard` multi-column flex grid used by both
//! `Recents` and `Examples`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use egui::{Color32, CornerRadius, CursorIcon, Pos2, Rect, Sense, Stroke, Vec2};
use lunarschem_core::Document;
use lunarschem_engine::Session;
use lunarschem_render::{
    Camera2d, LayerPalette, PalettePreset, Scene2d, SceneOptions, ViewportRect,
};
use serde_json::json;

use crate::app::RecentKind;
use crate::app::tabs::TabSlot;
use crate::app::types::{RecentDocEntry, ShellLayoutSnapshot};
use crate::canvas::paint::{paint_item, to_color32};
use crate::home::samples::{BuiltinSample, SampleDomain, SampleLevel, builtin_samples};
use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading};

const MAX_RECENT_SNAPSHOTS: usize = 24;

/// Active category tab on the 2-pane `Home -> Preferences` view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrefsCategory {
    #[default]
    Appearance,
    Typography,
    Navigation,
    Editing,
    Simulation,
    Tools,
    Ai,
    Updates,
}

impl PrefsCategory {
    /// Display title and group label for the Preferences category sidebar.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Typography => "Typography",
            Self::Navigation => "Navigation",
            Self::Editing => "Editing",
            Self::Simulation => "Simulation",
            Self::Tools => "Tools",
            Self::Ai => "AI",
            Self::Updates => "Updates",
        }
    }

    /// Subtitle describing this category pane.
    #[must_use]
    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::Appearance => "UI chrome theme and schematic canvas palette.",
            Self::Typography => "Bundled OFL fonts, UI scale, monospace sizing, and preview.",
            Self::Navigation => "Pan, zoom, and scroll behavior across the schematic canvas.",
            Self::Editing => "Undo history and what is kept after a document closes.",
            Self::Simulation => "Auto-fit and the browser simulation worker.",
            Self::Tools => {
                "The simulators and programs LunarSchem runs: the path in use, where it came \
                 from, and its version."
            }
            Self::Ai => {
                "Providers for the chat panel, their keys and models, and how the panel looks."
            }
            Self::Updates => "New versions of LunarSchem: checking for them and installing them.",
        }
    }

    /// Sidebar section group label.
    #[must_use]
    pub const fn group(self) -> &'static str {
        match self {
            Self::Appearance | Self::Typography => "LOOK",
            Self::Navigation | Self::Editing => "WORK",
            Self::Simulation | Self::Tools | Self::Ai | Self::Updates => "RUNTIME",
        }
    }

    /// All categories in display order.
    #[must_use]
    pub const fn all() -> [Self; 8] {
        [
            Self::Appearance,
            Self::Typography,
            Self::Navigation,
            Self::Editing,
            Self::Simulation,
            Self::Tools,
            Self::Ai,
            Self::Updates,
        ]
    }
}

/// Persistent Home-page search queries, filter pills, and cached `Scene2d` thumbnails.
#[derive(Default)]
pub struct HomeUiState {
    pub recents_query: String,
    pub examples_query: String,
    pub examples_level: Option<SampleLevel>,
    pub examples_domain: Option<SampleDomain>,
    pub shortcuts_query: String,
    pub(crate) about: crate::home::about::AboutState,
    pub prefs_category: PrefsCategory,
    thumb_cache: BTreeMap<(&'static str, &'static str), Arc<Scene2d>>,
    recent_doc_snapshots: BTreeMap<String, (u64, Document)>,
    recent_scene_cache: BTreeMap<(String, u64, &'static str), Arc<Scene2d>>,
    next_snapshot_seq: u64,
    /// Under 720 pt the menu starts folded; this unfolds it until the window widens.
    pub menu_open_narrow: bool,
    /// The Start page's tool rows are shown under the status line.
    pub status_expanded: bool,
    /// Home was drawn last frame (to notice it opening).
    pub(crate) visible: bool,
    missing_check_due: bool,
    preview_requests: BTreeSet<String>,
    preview_asked: BTreeSet<String>,
}

impl HomeUiState {
    /// Ask the host to check which recent files are missing (on opening Home and on Refresh).
    pub fn request_missing_check(&mut self) {
        self.missing_check_due = true;
    }

    /// Clear cached example thumbnails (called when an optional PDK pack is installed or removed).
    pub(crate) fn clear_thumb_cache(&mut self) {
        self.thumb_cache.clear();
    }

    /// For the host: whether a missing-file check is due. Clears the request.
    pub(crate) fn take_missing_check(&mut self) -> bool {
        std::mem::take(&mut self.missing_check_due)
    }

    /// For the host: recent files whose card has no preview yet. Each id is asked
    /// for once; the host reads the file (off the UI thread on desktop) and passes
    /// the text to [`HomeUiState::provide_recent_preview`].
    pub(crate) fn take_preview_requests(&mut self) -> Vec<String> {
        std::mem::take(&mut self.preview_requests)
            .into_iter()
            .collect()
    }

    /// Build a recent file's preview from its text. Text that does not load is ignored.
    pub(crate) fn provide_recent_preview(&mut self, id: &str, name: &str, text: &str) {
        let mut temp = Session::new();
        if temp
            .execute("doc.load", &json!({ "name": name, "text": text }))
            .is_ok()
        {
            self.record_recent_document(id, temp.document);
        }
    }

    /// Snapshot `doc` for a recent file so its `Scene2d` thumbnail persists after tab close.
    pub fn record_recent_document(&mut self, id: &str, doc: Document) {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return;
        }
        self.next_snapshot_seq = self.next_snapshot_seq.saturating_add(1);
        let seq = self.next_snapshot_seq;
        self.recent_doc_snapshots
            .insert(trimmed.to_owned(), (seq, doc));
        let key_prefix = trimmed.to_owned();
        self.recent_scene_cache
            .retain(|(k_id, k_seq, _), _| k_id != &key_prefix || *k_seq == seq);

        if self.recent_doc_snapshots.len() > MAX_RECENT_SNAPSHOTS
            && let Some(oldest_key) = self
                .recent_doc_snapshots
                .iter()
                .min_by_key(|(_, (s, _))| *s)
                .map(|(k, _)| k.clone())
        {
            self.recent_doc_snapshots.remove(&oldest_key);
            self.recent_scene_cache
                .retain(|(k_id, _, _), _| k_id != &oldest_key);
        }
    }

    /// Return (and lazily build once) the `Scene2d` preview for `sample` under `palette_preset`.
    pub(crate) fn sample_scene(
        &mut self,
        sample: &BuiltinSample,
        palette_preset: PalettePreset,
    ) -> Arc<Scene2d> {
        let key = (sample.id, palette_preset.as_str());
        if let Some(cached) = self.thumb_cache.get(&key) {
            return Arc::clone(cached);
        }

        let mut temp = Session::new();
        for &(sym_name, sym_text) in sample.symbols {
            let _ = temp.execute(
                "lib.register_symbol",
                &json!({ "name": sym_name, "text": sym_text }),
            );
        }
        let palette = LayerPalette::from_preset(palette_preset);
        let scene = if temp
            .execute(
                "doc.load",
                &json!({ "name": sample.doc_name, "text": sample.text }),
            )
            .is_ok()
        {
            Scene2d::from_document_with_resolver(
                &temp.document,
                &palette,
                &SceneOptions {
                    show_hidden_text: false,
                    show_pins: true,
                    ..SceneOptions::default()
                },
                &temp.display_resolver(),
                None,
                "",
            )
        } else {
            Scene2d::default()
        };
        let arc = Arc::new(scene);
        self.thumb_cache.insert(key, Arc::clone(&arc));
        arc
    }

    /// Resolve a `Scene2d` thumbnail for a `RecentDocEntry` from open tabs, built-in samples,
    /// or cached recent document snapshots.
    pub(crate) fn recent_scene(
        &mut self,
        entry: &RecentDocEntry,
        active_session: &Session,
        tabs: &[TabSlot],
        active_source_path: Option<&str>,
        palette_preset: PalettePreset,
    ) -> Option<Arc<Scene2d>> {
        let palette_key = palette_preset.as_str();
        let palette = LayerPalette::from_preset(palette_preset);
        let opts = SceneOptions {
            show_hidden_text: false,
            show_pins: true,
            ..SceneOptions::default()
        };

        // A layout or waveform file has no schematic to draw, and is not read as text.
        if !RecentKind::of(&entry.name).is_document() {
            return None;
        }

        // 1. Live active tab match.
        let active_matches = active_source_path.is_some_and(|p| p == entry.id)
            || active_session.document_name.as_deref() == Some(entry.id.as_str())
            || (entry.id == entry.name
                && active_session.document_name.as_deref() == Some(entry.name.as_str()));
        if active_matches {
            let rev = active_session.revision();
            let key = (entry.id.clone(), rev, palette_key);
            if let Some(cached) = self.recent_scene_cache.get(&key) {
                return Some(Arc::clone(cached));
            }
            let scene = Arc::new(Scene2d::from_document_with_resolver(
                &active_session.document,
                &palette,
                &opts,
                &active_session.display_resolver(),
                None,
                "",
            ));
            self.recent_scene_cache.insert(key, Arc::clone(&scene));
            return Some(scene);
        }

        // 2. Inactive open tab match.
        for slot in tabs {
            if let TabSlot::Inactive(tab) = slot {
                let matches = tab.source_path.as_deref() == Some(entry.id.as_str())
                    || tab.session.document_name.as_deref() == Some(entry.id.as_str())
                    || (entry.id == entry.name && tab.title() == entry.name);
                if matches {
                    let rev = tab.session.revision();
                    let key = (entry.id.clone(), rev, palette_key);
                    if let Some(cached) = self.recent_scene_cache.get(&key) {
                        return Some(Arc::clone(cached));
                    }
                    let scene = Arc::new(Scene2d::from_document_with_resolver(
                        &tab.session.document,
                        &palette,
                        &opts,
                        &tab.session.display_resolver(),
                        None,
                        "",
                    ));
                    self.recent_scene_cache.insert(key, Arc::clone(&scene));
                    return Some(scene);
                }
            }
        }

        // 3. Built-in curated sample match.
        if let Some(sample) = builtin_samples()
            .iter()
            .find(|s| s.id == entry.id || s.doc_name == entry.id || s.doc_name == entry.name)
        {
            return Some(self.sample_scene(sample, palette_preset));
        }

        // 4. Cached snapshot from an earlier open/save in this session.
        if let Some((seq, doc)) = self.recent_doc_snapshots.get(&entry.id) {
            let key = (entry.id.clone(), *seq, palette_key);
            if let Some(cached) = self.recent_scene_cache.get(&key) {
                return Some(Arc::clone(cached));
            }
            let scene = Arc::new(Scene2d::from_document_with_resolver(
                doc,
                &palette,
                &opts,
                &active_session.display_resolver(),
                None,
                "",
            ));
            self.recent_scene_cache.insert(key, Arc::clone(&scene));
            return Some(scene);
        }

        // 5. Ask the host to read the file, once.
        if self.preview_asked.insert(entry.id.clone()) {
            self.preview_requests.insert(entry.id.clone());
        }
        None
    }
}

/// Shared data model for one card in [`render_preview_card_grid`] (`Examples` & `Recents`).
pub(crate) struct PreviewCardSpec<'a> {
    pub(crate) reg_id: String,
    pub(crate) title: &'a str,
    pub(crate) subtitle: &'a str,
    pub(crate) meta: String,
    /// Drawn in the card when there is no preview.
    pub(crate) glyph: IconId,
    pub(crate) scene: Option<Arc<Scene2d>>,
    pub(crate) hover_text: Option<&'a str>,
    /// `Some` for a recent file: pin and remove on hover and in a right-click menu.
    pub(crate) recent: Option<RecentFlags>,
}

/// Pin and missing state of a recent file's card.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RecentFlags {
    pub(crate) pinned: bool,
    pub(crate) missing: bool,
    /// Kept in the browser's storage, and nowhere else that is known.
    pub(crate) in_browser: bool,
}

impl RecentFlags {
    const fn remove_label(self) -> &'static str {
        if self.in_browser {
            "Delete from This Browser..."
        } else {
            "Remove from Recent"
        }
    }
}

/// What a click on a preview card asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CardAction {
    Open,
    TogglePin,
    Remove,
}

/// Render a clickable [`UiTheme::card_frame`] with hover border highlight and `PointingHand` cursor.
pub(crate) fn clickable_card<R>(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    inner_width: f32,
    add_contents: impl FnOnce(&mut egui::Ui, bool) -> R,
) -> (egui::Response, R) {
    clickable_card_with_emphasis(ui, theme, inner_width, false, add_contents)
}

/// Clickable matte card with optional calm accent outline for primary actions.
pub(crate) fn clickable_card_with_emphasis<R>(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    inner_width: f32,
    primary: bool,
    add_contents: impl FnOnce(&mut egui::Ui, bool) -> R,
) -> (egui::Response, R) {
    let mut prepared = theme.card_frame().begin(ui);
    if primary {
        prepared.frame.fill = theme.surface_elevated;
        prepared.frame.stroke = Stroke::new(1.0_f32, theme.border_active.linear_multiply(0.85));
    }
    let hover_hint = ui.rect_contains_pointer(
        prepared
            .content_ui
            .available_rect_before_wrap()
            .expand(10.0),
    );
    let ret = prepared
        .content_ui
        .vertical(|ui| {
            ui.set_width(inner_width);
            ui.set_max_width(inner_width);
            add_contents(ui, hover_hint)
        })
        .inner;
    let space_resp = prepared.allocate_space(ui);
    let resp = space_resp
        .interact(Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if resp.hovered() {
        prepared.frame.stroke = Stroke::new(1.15_f32, theme.border_active);
        prepared.frame.fill = theme.surface_elevated;
    }
    prepared.paint(ui);
    (resp, ret)
}

/// Shared multi-column flex grid for both `Curated Examples` and `Recent Files`.
///
/// Returns the index into `items` of the clicked card, with what was asked.
pub(crate) fn render_preview_card_grid(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    palette_preset: PalettePreset,
    layout: &mut ShellLayoutSnapshot,
    items: &[PreviewCardSpec<'_>],
) -> Option<(usize, CardAction)> {
    if items.is_empty() {
        return None;
    }

    const CARD_CHROME_X: f32 = 22.0;
    let avail_w = ui.available_width().max(180.0);
    let body_size = ui.style().text_styles[&egui::TextStyle::Body].size;
    let target_card_outer = (body_size * 18.0).max(248.0);
    let spacing = ui.spacing().item_spacing.x;
    let cols = (((avail_w + spacing) / (target_card_outer + spacing)).floor() as usize).max(1);
    let card_outer_w =
        ((avail_w - spacing * (cols.saturating_sub(1) as f32)) / (cols as f32)).clamp(160.0, 360.0);
    let card_inner_w = (card_outer_w - CARD_CHROME_X).max(138.0);
    let thumb_h = (body_size * 7.8).clamp(96.0, 130.0);
    let desc_box_h = (body_size * 3.1).max(38.0);

    let mut clicked_idx = None;
    for (row_idx, row) in items.chunks(cols).enumerate() {
        ui.horizontal_top(|ui| {
            for (col_idx, item) in row.iter().enumerate() {
                let global_idx = row_idx * cols + col_idx;
                let mut card_resp = ui
                    .allocate_ui(Vec2::new(card_outer_w, 0.0), |ui| {
                        clickable_card(ui, theme, card_inner_w, |ui, _hovered| {
                            paint_card_thumbnail(
                                ui,
                                theme,
                                palette_preset,
                                item.scene.as_deref(),
                                item.glyph,
                                card_inner_w,
                                thumb_h,
                            );
                            ui.add_space(8.0);

                            ui.label(section_heading(item.title, theme));
                            ui.add_space(2.0);
                            let desc = if item.meta.is_empty() {
                                item.subtitle.to_owned()
                            } else {
                                format!("{} · {}", item.subtitle, item.meta)
                            };
                            ui.allocate_ui_with_layout(
                                Vec2::new(card_inner_w, desc_box_h),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    // One-line and two-line cards in a row end level.
                                    ui.set_min_height(desc_box_h);
                                    ui.add(egui::Label::new(muted_caption(desc, theme)).wrap());
                                },
                            );
                        })
                        .0
                    })
                    .inner;
                if let Some(tip) = item.hover_text {
                    card_resp = card_resp.on_hover_text(tip);
                }
                layout.register_rect(item.reg_id.clone(), card_resp.rect);
                let mut action = card_resp.clicked().then_some(CardAction::Open);
                if let Some(flags) = item.recent {
                    if let Some(picked) =
                        recent_card_controls(ui, theme, &card_resp, &item.reg_id, flags, layout)
                    {
                        action = Some(picked);
                    }
                    card_resp.context_menu(|ui| {
                        let pin = if flags.pinned { "Unpin" } else { "Pin to top" };
                        if ui.button(pin).clicked() {
                            action = Some(CardAction::TogglePin);
                            ui.close_menu();
                        }
                        if ui.button(flags.remove_label()).clicked() {
                            action = Some(CardAction::Remove);
                            ui.close_menu();
                        }
                    });
                }
                if let Some(action) = action {
                    clicked_idx = Some((global_idx, action));
                }
            }
        });
        ui.add_space(6.0);
    }
    clicked_idx
}

/// Pin and remove buttons over a recent card's corner, shown while the card is
/// hovered (and always for a pinned card's pin), plus the missing-file marker.
/// Added after the card, so they take the click.
fn recent_card_controls(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    card: &egui::Response,
    reg_id: &str,
    flags: RecentFlags,
    layout: &mut ShellLayoutSnapshot,
) -> Option<CardAction> {
    let hovered = ui.rect_contains_pointer(card.rect);
    let size = Vec2::splat(22.0);
    let top_right = card.rect.right_top() + Vec2::new(-12.0, 12.0);
    let remove_rect = Rect::from_min_size(top_right - Vec2::new(size.x, 0.0), size);
    let pin_rect = remove_rect.translate(Vec2::new(-size.x - 4.0, 0.0));
    let mut picked = None;
    let mut button = |rect: Rect, icon: IconId, tip: &str, suffix: &str, on: bool| {
        let resp = ui
            .interact(rect, ui.id().with((reg_id, suffix)), Sense::click())
            .on_hover_text(tip)
            .on_hover_cursor(CursorIcon::PointingHand);
        let fill = if resp.hovered() {
            theme.surface_elevated
        } else {
            theme.surface_card
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(5),
            fill,
            Stroke::new(1.0_f32, theme.border_subtle),
            egui::StrokeKind::Inside,
        );
        let color = if on { theme.accent } else { theme.text_muted };
        paint_icon(ui.painter(), rect.shrink(4.0), icon, color);
        layout.register_rect(format!("{reg_id}.{suffix}"), rect);
        resp.clicked()
    };
    if hovered || flags.pinned {
        let tip = if flags.pinned { "Unpin" } else { "Pin to top" };
        if button(pin_rect, IconId::Pin, tip, "pin", flags.pinned) {
            picked = Some(CardAction::TogglePin);
        }
    }
    if hovered
        && button(
            remove_rect,
            IconId::Close,
            flags.remove_label(),
            "remove",
            false,
        )
    {
        picked = Some(CardAction::Remove);
    }
    if flags.missing {
        let galley = ui.painter().layout_no_wrap(
            "File not found".to_owned(),
            egui::TextStyle::Small.resolve(ui.style()),
            theme.warning,
        );
        let at = card.rect.left_top() + Vec2::new(18.0, 16.0);
        let back = Rect::from_min_size(at, galley.size() + Vec2::new(10.0, 4.0));
        ui.painter().rect(
            back,
            CornerRadius::same(4),
            theme.surface_card,
            Stroke::new(1.0_f32, theme.warning),
            egui::StrokeKind::Inside,
        );
        ui.painter()
            .galley(back.min + Vec2::new(5.0, 2.0), galley, theme.warning);
    }
    picked
}

fn paint_card_thumbnail(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    palette_preset: PalettePreset,
    scene: Option<&Scene2d>,
    glyph: IconId,
    width: f32,
    height: f32,
) -> Rect {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(60.0), height), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return rect;
    }

    let palette = LayerPalette::from_preset(palette_preset);
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        to_color32(palette.background),
        Stroke::new(1.0_f32, theme.border_subtle),
        egui::StrokeKind::Inside,
    );

    // Faint blueprint grid inside thumbnail frame so sparse circuits sit on a composed stage.
    let grid_col = if theme.is_dark {
        Color32::from_white_alpha(6)
    } else {
        Color32::from_black_alpha(6)
    };
    let step = 20.0_f32;
    let mut gx = rect.left() + step;
    while gx < rect.right() - 4.0 {
        ui.painter().line_segment(
            [
                Pos2::new(gx, rect.top() + 2.0),
                Pos2::new(gx, rect.bottom() - 2.0),
            ],
            Stroke::new(1.0_f32, grid_col),
        );
        gx += step;
    }
    let mut gy = rect.top() + step;
    while gy < rect.bottom() - 4.0 {
        ui.painter().line_segment(
            [
                Pos2::new(rect.left() + 2.0, gy),
                Pos2::new(rect.right() - 2.0, gy),
            ],
            Stroke::new(1.0_f32, grid_col),
        );
        gy += step;
    }

    if let Some(scene) = scene
        && let Some(bounds) = scene.bounds
        && let Some(vp) = ViewportRect::new(
            f64::from(rect.left()),
            f64::from(rect.top()),
            f64::from(rect.width().max(1.0)),
            f64::from(rect.height().max(1.0)),
        )
    {
        let mut cam = Camera2d::default();
        cam.fit_to_bounds(&bounds, vp, 12.0);
        let clipped = ui.painter_at(rect.shrink(1.5));
        for item in &scene.items {
            paint_item(&clipped, item, &cam);
        }
        return rect;
    }

    // Stylized blueprint placeholder for closed recent files without cached scene geometry.
    let grid_col = to_color32(palette.grid).linear_multiply(0.5);
    let step = 16.0_f32;
    let mut x = rect.left() + step;
    while x < rect.right() - 4.0 {
        ui.painter().line_segment(
            [
                Pos2::new(x, rect.top() + 2.0),
                Pos2::new(x, rect.bottom() - 2.0),
            ],
            Stroke::new(1.0_f32, grid_col),
        );
        x += step;
    }
    let mut y = rect.top() + step;
    while y < rect.bottom() - 4.0 {
        ui.painter().line_segment(
            [
                Pos2::new(rect.left() + 2.0, y),
                Pos2::new(rect.right() - 2.0, y),
            ],
            Stroke::new(1.0_f32, grid_col),
        );
        y += step;
    }
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(30.0));
    paint_icon(
        ui.painter(),
        icon_rect,
        glyph,
        theme.accent.linear_multiply(0.85),
    );
    rect
}
