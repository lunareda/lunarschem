// SPDX-License-Identifier: GPL-3.0-or-later
//! [`ToastStack`]: short messages stacked above the bottom of a view.
//!
//! Timeouts are in seconds of `egui` time. A message only ages while it can be
//! seen and the pointer is not on it. Errors stay until dismissed or cleared.

use std::time::Duration;

use egui::{
    Align2, Area, Context, Id, Label, Order, Rect, RichText, ScrollArea, TextStyle, Ui, Vec2, pos2,
};

use crate::app::types::ShellLayoutSnapshot;
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;

/// The most messages shown, and the most kept without a scope.
pub const MAX_TOASTS: usize = 4;

/// Rows of text shown before a message scrolls.
const MAX_ROWS: f32 = 4.0;
const GAP: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Success,
    Warning,
    Error,
}

impl Severity {
    /// Seconds on screen, if the message goes away by itself.
    #[must_use]
    pub const fn timeout(self) -> Option<f64> {
        match self {
            Self::Info | Self::Success => Some(3.0),
            Self::Warning => Some(6.0),
            Self::Error => None,
        }
    }
}

#[derive(Debug, Clone)]
struct Toast {
    /// Order of arrival, and the id of its area.
    seq: u64,
    severity: Severity,
    text: String,
    /// A message replaces the one before it in the same slot.
    slot: Option<&'static str>,
    /// Shown only in the view with this id; `None` is every view.
    scope: Option<u64>,
    remaining: Option<f64>,
    /// When it was last seen, to age it by.
    seen: Option<f64>,
}

/// Which messages a window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastFilter {
    All,
    NoErrors,
    /// For a window other than the main one; it does not age the others.
    ErrorsOnly,
    /// For a document's own window: that document's messages, and the
    /// errors when `errors`. It does not age the others.
    Document {
        errors: bool,
    },
}

/// Where and what to draw.
#[derive(Debug, Clone, Copy)]
pub struct ToastView {
    /// The space the messages are centred in.
    pub bounds: Rect,
    /// The lower edge of the newest message.
    pub bottom: f32,
    /// On a phone: the upper edge of the newest message, which then spans
    /// the bounds, with older ones below it, clear of the bottom controls.
    pub top: Option<f32>,
    pub scope: Option<u64>,
    pub filter: ToastFilter,
}

#[derive(Debug, Clone, Default)]
pub struct ToastStack {
    items: Vec<Toast>,
    next_seq: u64,
    /// Views drawn in a window of their own, whose messages age there.
    elsewhere: Vec<u64>,
}

impl ToastStack {
    /// Show `text` in every view.
    pub fn push(&mut self, severity: Severity, text: impl Into<String>) {
        self.insert(None, None, severity, text.into());
    }

    /// Show `text` in the view `scope`, in place of the last message in `slot`.
    pub fn push_in(
        &mut self,
        scope: u64,
        slot: &'static str,
        severity: Severity,
        text: impl Into<String>,
    ) {
        self.insert(Some(scope), Some(slot), severity, text.into());
    }

    fn insert(
        &mut self,
        scope: Option<u64>,
        slot: Option<&'static str>,
        severity: Severity,
        text: String,
    ) {
        self.items.retain(|toast| {
            toast.scope != scope || (toast.text != text && (slot.is_none() || toast.slot != slot))
        });
        self.next_seq = self.next_seq.wrapping_add(1);
        self.items.push(Toast {
            seq: self.next_seq,
            severity,
            text,
            slot,
            scope,
            remaining: severity.timeout(),
            seen: None,
        });
        if scope.is_none() && self.items.iter().filter(|t| t.scope.is_none()).count() > MAX_TOASTS {
            // The oldest that would have gone anyway, else the oldest.
            let oldest = |timed: bool| {
                self.items
                    .iter()
                    .position(|t| t.scope.is_none() && (!timed || t.remaining.is_some()))
            };
            if let Some(index) = oldest(true).or_else(|| oldest(false))
                && index < self.items.len()
            {
                self.items.remove(index);
            }
        }
    }

    /// The text of the newest error.
    #[must_use]
    pub fn newest_error(&self) -> Option<&str> {
        self.items
            .iter()
            .rev()
            .find(|t| t.severity == Severity::Error)
            .map(|t| t.text.as_str())
    }

    /// The texts of every message held, oldest first.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.items.iter().map(|t| t.text.as_str())
    }

    #[must_use]
    pub fn slot_text(&self, scope: u64, slot: &str) -> Option<&str> {
        self.items
            .iter()
            .find(|t| t.scope == Some(scope) && t.slot == Some(slot))
            .map(|t| t.text.as_str())
    }

    /// Close the newest error, as its x does.
    pub fn dismiss_newest_error(&mut self) {
        if let Some(index) = self
            .items
            .iter()
            .rposition(|t| t.severity == Severity::Error)
        {
            self.items.remove(index);
        }
    }

    pub fn clear_errors(&mut self) {
        self.items.retain(|t| t.severity != Severity::Error);
    }

    pub fn clear_slot(&mut self, scope: u64, slot: &str) {
        self.items
            .retain(|t| t.scope != Some(scope) || t.slot != Some(slot));
    }

    /// Forget the messages of a view that is gone.
    pub fn clear_scope(&mut self, scope: u64) {
        self.items.retain(|t| t.scope != Some(scope));
    }

    /// Name the views drawn in windows of their own: the main window does not
    /// stop their messages from ageing.
    pub fn set_elsewhere(&mut self, scopes: Vec<u64>) {
        self.elsewhere = scopes;
    }

    /// Age the messages that `view` shows and drop those whose time is up.
    fn age(&mut self, now: f64, view: &ToastView) {
        let main = matches!(view.filter, ToastFilter::All | ToastFilter::NoErrors);
        for toast in &mut self.items {
            if !shows(view, toast) {
                let elsewhere = toast.scope.is_some_and(|s| self.elsewhere.contains(&s));
                if main && !elsewhere {
                    toast.seen = None;
                }
                continue;
            }
            if let (Some(remaining), Some(seen)) = (toast.remaining.as_mut(), toast.seen) {
                *remaining -= (now - seen).max(0.0);
            }
            toast.seen = Some(now);
        }
        self.items.retain(|t| t.remaining.is_none_or(|r| r > 0.0));
    }

    /// Draw the messages of `view`, newest at the bottom.
    ///
    /// The newest error's button is `toast.error.close`; a message in a slot is
    /// `toast.<slot>`, with its button `toast.<slot>.close`.
    pub fn show(
        &mut self,
        ctx: &Context,
        theme: &UiTheme,
        view: ToastView,
        layout: &mut ShellLayoutSnapshot,
    ) {
        let now = ctx.input(|i| i.time);
        if !now.is_finite() || !view.bounds.is_finite() || !view.bottom.is_finite() {
            return;
        }
        self.age(now, &view);

        let mut bottom = view.bottom;
        let mut top = view.top;
        let full_width = view.top.map(|_| {
            (view.bounds.width() - 16.0 - theme.pill_frame().total_margin().sum().x).max(0.0)
        });
        let mut newest_error = true;
        let mut dismissed = None;
        let shown = self.items.iter_mut().rev().filter(|t| shows(&view, t));
        for toast in shown.take(MAX_TOASTS) {
            let is_error = toast.severity == Severity::Error;
            let close_id = if is_error && std::mem::take(&mut newest_error) {
                "toast.error.close".to_owned()
            } else if let Some(slot) = toast.slot {
                format!("toast.{slot}.close")
            } else {
                format!("toast.close.{}", toast.seq)
            };
            let (pivot, y) = match top {
                Some(top) => (Align2::CENTER_TOP, top),
                None => (Align2::CENTER_BOTTOM, bottom),
            };
            let area = Area::new(Id::new(("toast", toast.seq)))
                .order(Order::Foreground)
                .pivot(pivot)
                .fixed_pos(pos2(view.bounds.center().x, y))
                .show(ctx, |ui| {
                    theme.pill_frame().show(ui, |ui| {
                        if let Some(width) = full_width {
                            ui.set_min_width(width);
                        }
                        let (close, rect) = message(ui, theme, toast, view.bounds.width());
                        layout.register_rect(close_id.as_str(), rect);
                        if close {
                            dismissed = Some(toast.seq);
                        }
                    });
                });
            let rect = area.response.rect;
            if let Some(slot) = toast.slot {
                layout.register_rect(format!("toast.{slot}"), rect);
            }
            if close_id == "toast.error.close" {
                layout.error_toast_rect = Some(rect);
            }
            bottom = rect.top() - GAP;
            top = top.map(|_| rect.bottom() + GAP);

            // The pointer holds the message while it is being read.
            if ctx.rect_contains_pointer(area.response.layer_id, rect) {
                toast.seen = None;
            } else if let Some(remaining) = toast.remaining
                && let Ok(delay) = Duration::try_from_secs_f64(remaining.max(0.0))
            {
                ctx.request_repaint_after(delay);
            }
        }
        if let Some(seq) = dismissed {
            self.items.retain(|t| t.seq != seq);
            ctx.request_repaint();
        }
    }
}

fn shows(view: &ToastView, toast: &Toast) -> bool {
    let error = toast.severity == Severity::Error;
    let kind = match view.filter {
        ToastFilter::All => true,
        ToastFilter::NoErrors => !error,
        ToastFilter::ErrorsOnly => error,
        ToastFilter::Document { errors } => {
            return match toast.scope {
                Some(scope) => view.scope == Some(scope),
                None => errors && error,
            };
        }
    };
    kind && toast.scope.is_none_or(|scope| view.scope == Some(scope))
}

/// The text and dismiss button. Returns whether it was pressed, and where it is.
fn message(ui: &mut Ui, theme: &UiTheme, toast: &Toast, width: f32) -> (bool, Rect) {
    let color = match toast.severity {
        Severity::Info => theme.accent,
        Severity::Success => theme.success,
        Severity::Warning => theme.warning,
        Severity::Error => theme.danger,
    };
    // Leaves room for the button, the frame and a margin at each side.
    let max_width = (width - 96.0).clamp(120.0, 580.0);
    let font = TextStyle::Body.resolve(ui.style());
    let row = ui.fonts(|f| f.row_height(&font));
    let size = ui
        .fonts(|f| f.layout(toast.text.clone(), font, color, max_width))
        .size();
    let size = Vec2::new(size.x.min(max_width) + 1.0, size.y.min(row * MAX_ROWS));
    ui.horizontal(|ui| {
        ui.allocate_ui(size, |ui| {
            ui.set_min_size(size);
            ScrollArea::vertical()
                .id_salt(("toast_text", toast.seq))
                .max_height(size.y)
                .min_scrolled_height(size.y)
                .show(ui, |ui| {
                    ui.set_width(size.x);
                    ui.add(Label::new(RichText::new(&toast.text).color(color)).wrap());
                });
        });
        let tip = if toast.severity == Severity::Error {
            "Dismiss error"
        } else {
            "Dismiss"
        };
        let close = icon_button(ui, IconId::Close, tip, theme.text_muted, true);
        (close.clicked(), close.rect)
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_text_replaces_and_the_oldest_timed_one_makes_room() {
        let mut stack = ToastStack::default();
        stack.push(Severity::Error, "a");
        stack.push(Severity::Info, "b");
        stack.push(Severity::Error, "a");
        assert_eq!(stack.texts().collect::<Vec<_>>(), ["b", "a"]);
        for text in ["c", "d", "e"] {
            stack.push(Severity::Error, text);
        }
        assert_eq!(stack.texts().collect::<Vec<_>>(), ["a", "c", "d", "e"]);
        assert_eq!(stack.newest_error(), Some("e"));
        stack.clear_errors();
        assert_eq!(stack.texts().count(), 0);
    }
}
