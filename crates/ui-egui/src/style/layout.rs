// SPDX-License-Identifier: GPL-3.0-or-later
//! Size classes and input modes for phones and touch screens.
//!
//! Two separate questions decide how the UI looks on a small or touch screen
//! ([the plan](../../../../plan/mobile-browser-layout.md)):
//!
//! - [`SizeClass`]: is the window a phone's? It decides the layout.
//! - [`InputMode`]: is the user using fingers or a mouse? It decides how big
//!   text and targets are, in both size classes, so a tablet used by touch
//!   gets bigger targets but keeps the regular layout.
//!
//! Both are read from one place, so no widget measures the window on its own.

use egui::{Context, Event, Id, Style, Vec2};

use super::typography::UiMetrics;

/// Windows narrower than this, in points, are phones.
pub const PHONE_MAX_WIDTH: f32 = 600.0;
/// Windows shorter than this, in points, are phones too: this catches a phone
/// held sideways, which is wide but only 360 to 430 points tall.
pub const PHONE_MAX_HEIGHT: f32 = 480.0;

/// Text is this much bigger in touch mode.
pub const TOUCH_FONT_BUMP: f32 = 2.0;
/// The biggest body size touch mode gives, in points.
pub const TOUCH_MAX_BODY: f32 = 17.0;
/// Labels and captions are never smaller than this in touch mode.
pub const TOUCH_LABEL_FLOOR: f32 = 12.0;
/// How far from a widget a finger may land and still hit it. With egui's
/// closest-widget hit test, a 22 pt button then takes taps over about 44 pt.
pub const TOUCH_INTERACT_RADIUS: f32 = 11.0;
/// How long a finger is held for a long press in touch mode, in seconds.
/// egui's own 0.8 s felt slow on a phone; a tap is far shorter than this.
pub const TOUCH_LONG_PRESS_SECONDS: f64 = 0.5;
/// How long a press may last and still be a click with a mouse: egui's default.
pub const POINTER_LONG_PRESS_SECONDS: f64 = 0.8;
/// Bars are at least this tall in touch mode.
pub const TOUCH_BAR_HEIGHT: f32 = 44.0;
/// The top bar is this tall on a phone held sideways, where height is short.
pub const SIDEWAYS_BAR_HEIGHT: f32 = 36.0;
/// Sheets on a phone held sideways open from the right, at most this wide.
pub const SIDE_SHEET_MAX_WIDTH: f32 = 360.0;

/// Which layout the window gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeClass {
    /// Below [`PHONE_MAX_WIDTH`] wide or [`PHONE_MAX_HEIGHT`] tall.
    Phone,
    /// Laptops, tablets and desktops: today's layout.
    Regular,
}

impl SizeClass {
    /// The class of a window of `size` points.
    #[must_use]
    pub fn of(size: Vec2) -> Self {
        if size.x < PHONE_MAX_WIDTH || size.y < PHONE_MAX_HEIGHT {
            Self::Phone
        } else {
            Self::Regular
        }
    }

    /// The class of the window `ctx` draws into.
    #[must_use]
    pub fn of_ctx(ctx: &Context) -> Self {
        Self::of(ctx.screen_rect().size())
    }

    /// Whether a window of `size` points is a phone held sideways: a phone,
    /// wider than it is tall. The dock then becomes a rail on the right and
    /// sheets open from the right.
    #[must_use]
    pub fn sideways(size: Vec2) -> bool {
        Self::of(size) == Self::Phone && size.x > size.y
    }

    /// Whether the window `ctx` draws into is a phone held sideways.
    #[must_use]
    pub fn sideways_ctx(ctx: &Context) -> bool {
        Self::sideways(ctx.screen_rect().size())
    }
}

/// Whether the user is using fingers or a mouse, trackpad or pen with hover.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputMode {
    #[default]
    Pointer,
    Touch,
}

impl InputMode {
    /// The mode after one frame's `events`: any touch switches to touch
    /// mode, and a pointer move or wheel turn with no touch in the same frame
    /// switches back. Browsers send a pointer move along with every touch, so
    /// a frame with both stays in touch mode.
    #[must_use]
    pub fn after(self, events: &[Event]) -> Self {
        let touched = events.iter().any(|e| matches!(e, Event::Touch { .. }));
        let pointer = events
            .iter()
            .any(|e| matches!(e, Event::PointerMoved(_) | Event::MouseWheel { .. }));
        if touched {
            Self::Touch
        } else if pointer {
            Self::Pointer
        } else {
            self
        }
    }

    /// The mode the app drew its last frame in.
    #[must_use]
    pub fn of_ctx(ctx: &Context) -> Self {
        ctx.data(|d| d.get_temp::<Self>(mode_id()))
            .unwrap_or_default()
    }

    /// Remember the mode for the widgets drawn this frame, and set how long
    /// a press lasts before it is a long press: shorter for fingers.
    pub(crate) fn store(self, ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(mode_id(), self));
        let seconds = match self {
            Self::Touch => TOUCH_LONG_PRESS_SECONDS,
            Self::Pointer => POINTER_LONG_PRESS_SECONDS,
        };
        ctx.options_mut(|o| {
            if o.input_options.max_click_duration != seconds {
                o.input_options.max_click_duration = seconds;
            }
        });
    }
}

fn mode_id() -> Id {
    Id::new("ferroschem_input_mode")
}

/// The body size touch mode uses for a chosen `body` size.
#[must_use]
pub fn touch_body(body: f32) -> f32 {
    (body + TOUCH_FONT_BUMP).min(TOUCH_MAX_BODY.max(body))
}

/// Wider gaps and a longer reach for fingers.
pub(crate) fn apply_touch_spacing(style: &mut Style) {
    style.interaction.interact_radius = TOUCH_INTERACT_RADIUS;
    style.spacing.item_spacing.x = style.spacing.item_spacing.x.max(10.0);
    style.spacing.button_padding = egui::vec2(6.0, 3.0);
}

/// Taller bars for fingers.
pub(crate) fn apply_touch_metrics(metrics: &mut UiMetrics) {
    metrics.top_bar_height = metrics.top_bar_height.max(TOUCH_BAR_HEIGHT);
    metrics.history_bar_height = metrics.history_bar_height.max(TOUCH_BAR_HEIGHT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_phone_wider_than_tall_is_sideways() {
        assert!(SizeClass::sideways(Vec2::new(844.0, 390.0)));
        assert!(!SizeClass::sideways(Vec2::new(390.0, 844.0)));
        // A wide, tall window is a laptop, not a sideways phone.
        assert!(!SizeClass::sideways(Vec2::new(1280.0, 800.0)));
        // A small square window is a phone, but not held sideways.
        assert!(!SizeClass::sideways(Vec2::new(400.0, 400.0)));
    }
}
