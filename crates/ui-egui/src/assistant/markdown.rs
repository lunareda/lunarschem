// SPDX-License-Identifier: GPL-3.0-or-later
//! Markdown in answer bubbles: headings, emphasis, lists, quotes, code, links,
//! rules and tables, drawn with the theme's colours and the text roles.
//!
//! The text comes from a model, so it is treated as hostile: raw HTML shows as
//! plain text, images show as their alt text (nothing remote is loaded), only
//! web and mail links open, and the parse is capped in size, depth and block
//! count. An unfinished answer (an open code fence while it streams) parses
//! like any other text. The parsed form is cached per frame, so a long
//! conversation is not parsed again on every repaint.

use std::sync::Arc;

use egui::cache::{ComputerMut, FrameCache};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Color32, CornerRadius, FontFamily, FontId, Frame, Galley, Layout, Margin, RichText,
    ScrollArea, Stroke, TextStyle, Ui, Vec2,
};

mod parse;

use self::parse::{Block, Document, Span, parse};

use crate::assistant::bubbles::footer_button;
use crate::style::theme::UiTheme;
use crate::style::typography::{panel_title_style, section_heading_style};

/// Longest link address shown on hover.
const MAX_LINK_TIP: usize = 200;

#[derive(Default)]
struct ParseText;

impl ComputerMut<&str, Arc<Document>> for ParseText {
    fn compute(&mut self, text: &str) -> Arc<Document> {
        Arc::new(parse(text))
    }
}

type ParseCache = FrameCache<Arc<Document>, ParseText>;

/// Fonts and colours for one bubble.
struct Look<'a> {
    theme: &'a UiTheme,
    compact: bool,
    body: FontId,
    bold_family: FontFamily,
    mono_family: FontFamily,
}

impl<'a> Look<'a> {
    fn new(ui: &Ui, theme: &'a UiTheme, compact: bool) -> Self {
        let styles = &ui.style().text_styles;
        let body_style = if compact {
            TextStyle::Small
        } else {
            TextStyle::Body
        };
        let body = styles
            .get(&body_style)
            .cloned()
            .unwrap_or_else(|| FontId::proportional(13.0));
        // The bold family only exists once the fonts are loaded; the heading
        // style names whichever family is ready.
        let bold_family = styles
            .get(&section_heading_style())
            .map_or(FontFamily::Proportional, |f| f.family.clone());
        let mono_family = styles
            .get(&TextStyle::Monospace)
            .map_or(FontFamily::Monospace, |f| f.family.clone());
        Self {
            theme,
            compact,
            body,
            bold_family,
            mono_family,
        }
    }

    fn heading_font(&self, ui: &Ui, level: u8) -> FontId {
        let role = match (self.compact, level) {
            (false, 1) => Some(panel_title_style()),
            (false, 2) | (true, 1) => Some(section_heading_style()),
            _ => None,
        };
        role.and_then(|r| ui.style().text_styles.get(&r).cloned())
            .unwrap_or_else(|| FontId::new(self.body.size, self.bold_family.clone()))
    }

    fn mono(&self) -> FontId {
        FontId::new((self.body.size * 0.95).round(), self.mono_family.clone())
    }
}

/// Draw `text` as Markdown, no wider than `width`.
pub(crate) fn show(ui: &mut Ui, text: &str, theme: &UiTheme, compact: bool, width: f32) {
    let doc = ui
        .ctx()
        .memory_mut(|m| m.caches.cache::<ParseCache>().get(text));
    let look = Look::new(ui, theme, compact);
    ui.set_max_width(width.max(40.0));
    ui.spacing_mut().item_spacing.y = if compact { 3.0 } else { 6.0 };
    show_blocks(ui, &doc.blocks, &look, theme.text_primary, 0);
    if doc.cut_short {
        ui.label(
            RichText::new("This answer is too long to format in full; Copy gives all of it.")
                .small()
                .color(theme.text_muted),
        );
    }
}

fn show_blocks(ui: &mut Ui, blocks: &[Block], look: &Look<'_>, color: Color32, depth: usize) {
    for (idx, block) in blocks.iter().enumerate() {
        ui.push_id(idx, |ui| match block {
            Block::Paragraph(spans) => rich_text(ui, spans, look, &look.body, color, true),
            Block::Heading { level, spans } => {
                if idx > 0 {
                    ui.add_space(if look.compact { 1.0 } else { 4.0 });
                }
                let font = look.heading_font(ui, *level);
                rich_text(ui, spans, look, &font, color, true);
            }
            Block::List { start, items } => show_list(ui, *start, items, look, color, depth),
            Block::Quote(inner) => {
                let drawn = ui.horizontal_top(|ui| {
                    ui.add_space(10.0);
                    ui.vertical(|ui| show_blocks(ui, inner, look, look.theme.text_muted, depth));
                });
                let rect = drawn.response.rect;
                let x = rect.left() + 3.0;
                ui.painter().line_segment(
                    [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                    Stroke::new(2.0_f32, look.theme.border_active),
                );
            }
            Block::Code { lang, code } => show_code(ui, lang, code, look),
            Block::Rule => {
                let height = if look.compact { 6.0 } else { 10.0 };
                let size = Vec2::new(ui.available_width(), height);
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                let stroke = Stroke::new(1.0_f32, look.theme.text_muted.gamma_multiply(0.6));
                ui.painter().hline(rect.x_range(), rect.center().y, stroke);
            }
            Block::Table { header, rows } => show_table(ui, header, rows, look, color),
        });
    }
}

fn show_list(
    ui: &mut Ui,
    start: Option<u64>,
    items: &[Vec<Block>],
    look: &Look<'_>,
    color: Color32,
    depth: usize,
) {
    let last = start.map(|s| s.saturating_add(items.len() as u64));
    let digits = last.map_or(1, |n| n.to_string().len()) as f32;
    let marker_width = look.body.size
        * if start.is_some() {
            0.6 * digits + 0.6
        } else {
            1.0
        };
    for (n, item) in items.iter().enumerate() {
        let marker = match start {
            Some(s) => format!("{}.", s.saturating_add(n as u64)),
            None if depth.is_multiple_of(2) => "•".to_owned(),
            None => "–".to_owned(),
        };
        ui.push_id(n, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = look.body.size * 0.4;
                ui.allocate_ui_with_layout(
                    Vec2::new(marker_width, look.body.size),
                    Layout::right_to_left(Align::Min),
                    |ui| ui.label(RichText::new(marker).font(look.body.clone()).color(color)),
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = if look.compact { 2.0 } else { 3.0 };
                    show_blocks(ui, item, look, color, depth + 1);
                });
            });
        });
    }
}

fn show_code(ui: &mut Ui, lang: &str, code: &str, look: &Look<'_>) {
    let theme = look.theme;
    Frame::new()
        .fill(theme.surface_base)
        .stroke(Stroke::new(1.0_f32, theme.border_subtle))
        .corner_radius(CornerRadius::same(theme.card_rounding / 2))
        .inner_margin(Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if !lang.is_empty() {
                    ui.label(
                        RichText::new(lang)
                            .font(look.body.clone())
                            .color(theme.text_muted),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if footer_button(ui, "Copy", theme).clicked() {
                        ui.ctx().copy_text(code.to_owned());
                    }
                });
            });
            ScrollArea::horizontal()
                .id_salt("md.code")
                .auto_shrink([true, true])
                .show(ui, |ui| {
                    let mut job = LayoutJob::single_section(
                        code.to_owned(),
                        TextFormat::simple(look.mono(), theme.text_primary),
                    );
                    job.wrap.max_width = f32::INFINITY;
                    let galley = ui.fonts(|f| f.layout_job(job));
                    ui.add(egui::Label::new(galley).selectable(true));
                });
        });
}

fn show_table(
    ui: &mut Ui,
    header: &[Vec<Span>],
    rows: &[Vec<Vec<Span>>],
    look: &Look<'_>,
    color: Color32,
) {
    let columns = rows
        .iter()
        .map(Vec::len)
        .chain([header.len()])
        .max()
        .unwrap_or(0);
    let bold = FontId::new(look.body.size, look.bold_family.clone());
    ScrollArea::horizontal()
        .id_salt("md.table")
        .auto_shrink([true, true])
        .show(ui, |ui| {
            egui::Grid::new("md.table.grid")
                .min_row_height(look.body.size)
                .spacing([look.body.size, if look.compact { 2.0 } else { 4.0 }])
                .show(ui, |ui| {
                    for (r, row) in std::iter::once(header)
                        .chain(rows.iter().map(Vec::as_slice))
                        .enumerate()
                    {
                        let font = if r == 0 { &bold } else { &look.body };
                        for c in 0..columns {
                            let cell = row.get(c).map(Vec::as_slice).unwrap_or_default();
                            rich_text(ui, cell, look, font, color, false);
                        }
                        ui.end_row();
                    }
                });
        });
}

/// One run of styled text as a selectable label, wrapped when `wrap` is set.
/// Links are underlined; a click on one opens it in a new browser tab.
fn rich_text(
    ui: &mut Ui,
    spans: &[Span],
    look: &Look<'_>,
    font: &FontId,
    color: Color32,
    wrap: bool,
) {
    let theme = look.theme;
    let mut job = LayoutJob::default();
    let mut links: Vec<Option<&str>> = Vec::new();
    for span in spans.iter().filter(|s| !s.text.is_empty()) {
        let font_id = if span.code {
            look.mono()
        } else if span.bold && font.family == look.body.family {
            FontId::new(font.size, look.bold_family.clone())
        } else {
            font.clone()
        };
        let link_stroke = Stroke::new(1.0_f32, theme.accent);
        let format = TextFormat {
            font_id,
            color: if span.link.is_some() {
                theme.accent
            } else {
                color
            },
            background: if span.code {
                theme.surface_base
            } else {
                Color32::TRANSPARENT
            },
            italics: span.italic,
            strikethrough: if span.strike {
                Stroke::new(1.0_f32, color)
            } else {
                Stroke::NONE
            },
            underline: if span.link.is_some() {
                link_stroke
            } else {
                Stroke::NONE
            },
            ..Default::default()
        };
        job.append(&span.text, 0.0, format);
        links.push(span.link.as_deref());
    }
    if job.text.is_empty() {
        ui.label("");
        return;
    }
    job.wrap.max_width = if wrap {
        ui.available_width().max(1.0)
    } else {
        f32::INFINITY
    };
    let galley = ui.fonts(|f| f.layout_job(job));
    let response = ui.add(egui::Label::new(galley.clone()).selectable(true));
    if links.iter().all(Option::is_none) {
        return;
    }
    let Some(url) = response
        .hover_pos()
        .and_then(|p| section_at(&galley, p - response.rect.min))
        .and_then(|s| links.get(s).copied().flatten())
    else {
        return;
    };
    let tip: String = url.chars().take(MAX_LINK_TIP).collect();
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip);
    if response.clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
    }
}

/// Index of the layout section under `pos`, relative to the galley's corner.
fn section_at(galley: &Galley, pos: Vec2) -> Option<usize> {
    let row = galley
        .rows
        .iter()
        .find(|r| pos.y >= r.rect.top() && pos.y < r.rect.bottom())?;
    row.glyphs
        .iter()
        .find(|g| pos.x >= g.pos.x && pos.x < g.pos.x + g.advance_width)
        .map(|g| g.section_index as usize)
}
