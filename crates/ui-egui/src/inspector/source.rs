// SPDX-License-Identifier: GPL-3.0-or-later
//! Structured SPICE independent source editor (`vsource` / `isource`) with two-way
//! expression parsing and formatting (`DC`, `PULSE`, `SINE`, `EXP`, `PWL`, `SFFM`, `AC`,
//! and `Custom` fallback).

use egui::{Key, RichText, TextEdit};
use serde_json::Value;

use crate::app::{LunarSchemUi, ShellLayoutSnapshot};
use crate::components::select::Select;
use crate::components::text_access::AcceptSetValue;
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading};

/// Waveform function family for an independent voltage or current source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Dc,
    Pulse,
    Sine,
    Exp,
    Pwl,
    Sffm,
    Custom,
}

impl SourceKind {
    const ALL: [Self; 7] = [
        Self::Dc,
        Self::Pulse,
        Self::Sine,
        Self::Exp,
        Self::Pwl,
        Self::Sffm,
        Self::Custom,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Dc => "DC / AC Only",
            Self::Pulse => "PULSE (Square / Clock)",
            Self::Sine => "SINE (Sinusoid)",
            Self::Exp => "EXP (Exponential)",
            Self::Pwl => "PWL (Piecewise Linear)",
            Self::Sffm => "SFFM (FM Sine)",
            Self::Custom => "Custom Expression",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PulseParams {
    pub initial: String,
    pub pulsed: String,
    pub delay: String,
    pub rise: String,
    pub fall: String,
    pub width: String,
    pub period: String,
    pub ncycles: String,
}

impl Default for PulseParams {
    fn default() -> Self {
        Self {
            initial: "0".to_owned(),
            pulsed: "3.3".to_owned(),
            delay: "0".to_owned(),
            rise: "1n".to_owned(),
            fall: "1n".to_owned(),
            width: "50n".to_owned(),
            period: "100n".to_owned(),
            ncycles: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SineParams {
    pub offset: String,
    pub amplitude: String,
    pub freq: String,
    pub delay: String,
    pub theta: String,
    pub phase: String,
}

impl Default for SineParams {
    fn default() -> Self {
        Self {
            offset: "0".to_owned(),
            amplitude: "1".to_owned(),
            freq: "1k".to_owned(),
            delay: String::new(),
            theta: String::new(),
            phase: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpParams {
    pub v1: String,
    pub v2: String,
    pub td1: String,
    pub tau1: String,
    pub td2: String,
    pub tau2: String,
}

impl Default for ExpParams {
    fn default() -> Self {
        Self {
            v1: "0".to_owned(),
            v2: "3.3".to_owned(),
            td1: "0".to_owned(),
            tau1: "1u".to_owned(),
            td2: "5u".to_owned(),
            tau2: "2u".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SffmParams {
    pub offset: String,
    pub amplitude: String,
    pub carrier_freq: String,
    pub mod_index: String,
    pub signal_freq: String,
}

impl Default for SffmParams {
    fn default() -> Self {
        Self {
            offset: "0".to_owned(),
            amplitude: "1".to_owned(),
            carrier_freq: "1Meg".to_owned(),
            mod_index: "1".to_owned(),
            signal_freq: "10k".to_owned(),
        }
    }
}

/// Structured representation of a SPICE independent source `value=` attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSpec {
    pub kind: SourceKind,
    pub dc: String,
    pub ac_mag: String,
    pub ac_phase: String,
    pub pulse: PulseParams,
    pub sine: SineParams,
    pub exp: ExpParams,
    pub pwl: Vec<(String, String)>,
    pub sffm: SffmParams,
    pub custom_raw: String,
}

impl Default for SourceSpec {
    fn default() -> Self {
        Self {
            kind: SourceKind::Dc,
            dc: String::new(),
            ac_mag: String::new(),
            ac_phase: String::new(),
            pulse: PulseParams::default(),
            sine: SineParams::default(),
            exp: ExpParams::default(),
            pwl: vec![
                ("0".to_owned(), "0".to_owned()),
                ("10n".to_owned(), "3.3".to_owned()),
            ],
            sffm: SffmParams::default(),
            custom_raw: String::new(),
        }
    }
}

/// Cached editor state synced to one inspected source instance.
#[derive(Debug, Clone)]
pub(crate) struct SourceEditorDraft {
    pub tab_id: u64,
    pub instance_idx: usize,
    pub synced_raw: String,
    pub spec: SourceSpec,
}

/// Parse an independent source `value=` string into [`SourceSpec`].
#[must_use]
pub fn parse_source_value(raw: &str) -> SourceSpec {
    let trimmed = raw.trim();
    let mut spec = SourceSpec {
        custom_raw: trimmed.to_owned(),
        ..SourceSpec::default()
    };
    if trimmed.is_empty() {
        return spec;
    }

    let tokens = tokenize_source(trimmed);
    let mut idx = 0usize;
    let mut seen_kind: Option<SourceKind> = None;

    while let Some(tok) = tokens.get(idx) {
        let lower = tok.to_ascii_lowercase();
        if let Some((fn_name, paren_args)) = split_call_token(&lower, tok) {
            if !assign_transient_fn(&mut spec, &mut seen_kind, fn_name, &paren_args) {
                spec.kind = SourceKind::Custom;
                return spec;
            }
            idx += 1;
            continue;
        }

        match lower.as_str() {
            "dc" => {
                let Some(val) = tokens.get(idx + 1).filter(|t| !is_keyword(t)) else {
                    spec.kind = SourceKind::Custom;
                    return spec;
                };
                spec.dc = (*val).to_owned();
                idx += 2;
            }
            "ac" => {
                let Some(mag) = tokens.get(idx + 1).filter(|t| !is_keyword(t)) else {
                    spec.kind = SourceKind::Custom;
                    return spec;
                };
                spec.ac_mag = (*mag).to_owned();
                idx += 2;
                if let Some(phase) = tokens
                    .get(idx)
                    .filter(|t| !is_keyword(t) && !looks_like_call(t))
                {
                    spec.ac_phase = (*phase).to_owned();
                    idx += 1;
                }
            }
            "pulse" | "sin" | "sine" | "exp" | "pwl" | "sffm" => {
                // Handle space-separated `pulse (a b ...)` or `pulse a b ...` without parens.
                let mut rest_idx = idx + 1;
                let mut args = Vec::new();
                while let Some(arg) = tokens.get(rest_idx) {
                    if is_keyword(arg) || looks_like_call(arg) {
                        break;
                    }
                    let clean = arg.trim_matches(['(', ')', ',']);
                    if !clean.is_empty() {
                        args.push(clean.to_owned());
                    }
                    rest_idx += 1;
                }
                let ok = assign_transient_fn(&mut spec, &mut seen_kind, &lower, &args);
                if !ok {
                    spec.kind = SourceKind::Custom;
                    return spec;
                }
                idx = rest_idx;
            }
            _ if idx == 0 && tokens.len() == 1 => {
                spec.dc = (*tok).to_owned();
                idx += 1;
            }
            _ if spec.dc.is_empty() && !is_keyword(tok) => {
                spec.dc = (*tok).to_owned();
                idx += 1;
            }
            _ => {
                spec.kind = SourceKind::Custom;
                return spec;
            }
        }
    }

    spec.kind = seen_kind.unwrap_or(SourceKind::Dc);
    spec
}

/// Format a [`SourceSpec`] back into valid SPICE source value syntax.
#[must_use]
pub fn format_source_value(spec: &SourceSpec) -> String {
    if spec.kind == SourceKind::Custom {
        return spec.custom_raw.trim().to_owned();
    }

    let mut parts: Vec<String> = Vec::new();
    let dc = spec.dc.trim();
    let ac_mag = spec.ac_mag.trim();
    let ac_phase = spec.ac_phase.trim();

    if spec.kind == SourceKind::Dc && ac_mag.is_empty() {
        return if dc.is_empty() {
            "0".to_owned()
        } else {
            dc.to_owned()
        };
    }

    if !dc.is_empty() {
        parts.push(format!("dc {dc}"));
    }
    if !ac_mag.is_empty() {
        if ac_phase.is_empty() {
            parts.push(format!("ac {ac_mag}"));
        } else {
            parts.push(format!("ac {ac_mag} {ac_phase}"));
        }
    }

    match spec.kind {
        SourceKind::Dc => {}
        SourceKind::Pulse => {
            let mut args = vec![
                nz_or(&spec.pulse.initial, "0"),
                nz_or(&spec.pulse.pulsed, "3.3"),
                nz_or(&spec.pulse.delay, "0"),
                nz_or(&spec.pulse.rise, "1n"),
                nz_or(&spec.pulse.fall, "1n"),
                nz_or(&spec.pulse.width, "50n"),
                nz_or(&spec.pulse.period, "100n"),
            ];
            let ncyc = spec.pulse.ncycles.trim();
            if !ncyc.is_empty() {
                args.push(ncyc.to_owned());
            }
            parts.push(format!("pulse({})", args.join(" ")));
        }
        SourceKind::Sine => {
            let mut args = vec![
                nz_or(&spec.sine.offset, "0"),
                nz_or(&spec.sine.amplitude, "1"),
                nz_or(&spec.sine.freq, "1k"),
            ];
            let optional = [
                spec.sine.delay.trim(),
                spec.sine.theta.trim(),
                spec.sine.phase.trim(),
            ];
            let last_nonempty = optional.iter().rposition(|s| !s.is_empty());
            if let Some(last) = last_nonempty {
                for slot in &optional[..=last] {
                    args.push(if slot.is_empty() {
                        "0".to_owned()
                    } else {
                        (*slot).to_owned()
                    });
                }
            }
            parts.push(format!("sin({})", args.join(" ")));
        }
        SourceKind::Exp => {
            let args = [
                nz_or(&spec.exp.v1, "0"),
                nz_or(&spec.exp.v2, "3.3"),
                nz_or(&spec.exp.td1, "0"),
                nz_or(&spec.exp.tau1, "1u"),
                nz_or(&spec.exp.td2, "5u"),
                nz_or(&spec.exp.tau2, "2u"),
            ];
            parts.push(format!("exp({})", args.join(" ")));
        }
        SourceKind::Pwl => {
            let mut flat = Vec::with_capacity(spec.pwl.len() * 2);
            for (t, v) in &spec.pwl {
                let tt = t.trim();
                let vv = v.trim();
                if !tt.is_empty() && !vv.is_empty() {
                    flat.push(tt.to_owned());
                    flat.push(vv.to_owned());
                }
            }
            if flat.is_empty() {
                flat.push("0".to_owned());
                flat.push("0".to_owned());
            }
            parts.push(format!("pwl({})", flat.join(" ")));
        }
        SourceKind::Sffm => {
            let args = [
                nz_or(&spec.sffm.offset, "0"),
                nz_or(&spec.sffm.amplitude, "1"),
                nz_or(&spec.sffm.carrier_freq, "1Meg"),
                nz_or(&spec.sffm.mod_index, "1"),
                nz_or(&spec.sffm.signal_freq, "10k"),
            ];
            parts.push(format!("sffm({})", args.join(" ")));
        }
        SourceKind::Custom => {}
    }

    parts.join(" ")
}

fn nz_or(s: &str, fallback: &str) -> String {
    let t = s.trim();
    if t.is_empty() {
        fallback.to_owned()
    } else {
        t.to_owned()
    }
}

fn tokenize_source(input: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        let mut paren_depth = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'(' | b'{' => paren_depth += 1,
                b')' | b'}' => paren_depth = paren_depth.saturating_sub(1),
                b if b.is_ascii_whitespace() && paren_depth == 0 => break,
                _ => {}
            }
            i += 1;
        }
        out.push(&input[start..i]);
    }
    out
}

fn split_call_token<'a>(lower: &'a str, orig: &'a str) -> Option<(&'a str, Vec<String>)> {
    let open = orig.find('(')?;
    if !orig.ends_with(')') || open == 0 {
        return None;
    }
    let name = &lower[..open];
    let inner = &orig[open + 1..orig.len() - 1];
    let args = inner
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    Some((name, args))
}

fn looks_like_call(tok: &str) -> bool {
    let lower = tok.to_ascii_lowercase();
    matches!(
        lower.split('(').next().unwrap_or(""),
        "pulse" | "sin" | "sine" | "exp" | "pwl" | "sffm"
    ) && tok.contains('(')
}

fn is_keyword(tok: &str) -> bool {
    matches!(
        tok.to_ascii_lowercase().as_str(),
        "dc" | "ac" | "pulse" | "sin" | "sine" | "exp" | "pwl" | "sffm"
    )
}

fn assign_transient_fn(
    spec: &mut SourceSpec,
    seen_kind: &mut Option<SourceKind>,
    name: &str,
    args: &[String],
) -> bool {
    if seen_kind.is_some() {
        return false;
    }
    let get = |i: usize| args.get(i).cloned().unwrap_or_default();
    match name {
        "pulse" => {
            *seen_kind = Some(SourceKind::Pulse);
            spec.pulse = PulseParams {
                initial: get(0),
                pulsed: get(1),
                delay: get(2),
                rise: get(3),
                fall: get(4),
                width: get(5),
                period: get(6),
                ncycles: get(7),
            };
            args.len() <= 8
        }
        "sin" | "sine" => {
            *seen_kind = Some(SourceKind::Sine);
            spec.sine = SineParams {
                offset: get(0),
                amplitude: get(1),
                freq: get(2),
                delay: get(3),
                theta: get(4),
                phase: get(5),
            };
            args.len() <= 6
        }
        "exp" => {
            *seen_kind = Some(SourceKind::Exp);
            spec.exp = ExpParams {
                v1: get(0),
                v2: get(1),
                td1: get(2),
                tau1: get(3),
                td2: get(4),
                tau2: get(5),
            };
            args.len() <= 6
        }
        "pwl" => {
            if args.is_empty() || !args.len().is_multiple_of(2) {
                return false;
            }
            *seen_kind = Some(SourceKind::Pwl);
            spec.pwl = args
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| (pair[0].clone(), pair[1].clone()))
                .collect();
            true
        }
        "sffm" => {
            *seen_kind = Some(SourceKind::Sffm);
            spec.sffm = SffmParams {
                offset: get(0),
                amplitude: get(1),
                carrier_freq: get(2),
                mod_index: get(3),
                signal_freq: get(4),
            };
            args.len() <= 5
        }
        _ => false,
    }
}

/// Selected source instance context passed to [`show_source_editor`].
pub(crate) struct SourceEditorTarget<'a> {
    pub(crate) instance_idx: usize,
    pub(crate) target: &'a Value,
    pub(crate) current_value: &'a str,
    pub(crate) is_current_source: bool,
    pub(crate) panel_width: f32,
}

/// Outcome returned by [`show_source_spec_form`] (shared by Inspector and the popup dialog).
#[derive(Debug, Default)]
pub(crate) struct SourceFormOutcome {
    pub(crate) commit_now: bool,
    pub(crate) preset_value: Option<&'static str>,
}

/// Presentation options for [`show_source_spec_form`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct SourceFormOptions {
    pub(crate) is_current_source: bool,
    pub(crate) max_width: f32,
    /// The form is followed by a field for the SPICE line, so it shows neither the line nor an
    /// editor for a custom expression itself.
    pub(crate) line_below: bool,
}

/// Reusable structured SPICE source waveform form (`vsource` or `isource`).
pub(crate) fn show_source_spec_form(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    spec: &mut SourceSpec,
    opts: SourceFormOptions,
    id_salt: impl std::hash::Hash + Copy,
) -> SourceFormOutcome {
    let SourceFormOptions {
        is_current_source,
        max_width,
        line_below,
    } = opts;
    let mut outcome = SourceFormOutcome::default();
    let unit = if is_current_source { "A" } else { "V" };
    let presets: &[(&str, &str, &str)] = if is_current_source {
        &[
            ("dc1m", "DC 1mA", "1m"),
            ("dc100u", "DC 100uA", "100u"),
            ("pulse", "Pulse 0-1mA", "pulse(0 1m 0 1n 1n 50n 100n)"),
            ("sine", "Sine 1kHz", "sin(0 1m 1k)"),
            ("ac1", "AC 1A", "dc 0 ac 1"),
        ]
    } else {
        &[
            ("dc3v3", "DC 3.3V", "3.3"),
            ("dc1v8", "DC 1.8V", "1.8"),
            ("pulse", "Pulse 0-3.3V", "pulse(0 3.3 0 1n 1n 50n 100n)"),
            ("sine", "Sine 1kHz", "sin(0 1 1k)"),
            ("ac1", "AC 1V", "dc 0 ac 1"),
        ]
    };

    ui.horizontal_wrapped(|ui| {
        let prefix = if is_current_source {
            "isource"
        } else {
            "vsource"
        };
        for &(slug, label, value) in presets {
            let btn = ui.small_button(label).on_hover_text(value);
            if btn.clicked() {
                outcome.preset_value = Some(value);
            }
            layout.register_rect(format!("inspector.{prefix}.preset.{slug}"), btn.rect);
        }
    });
    if outcome.preset_value.is_some() {
        return outcome;
    }

    let inner_w = ui.available_width().min(max_width).max(120.0);
    let mut kind = spec.kind;
    ui.add_space(4.0);
    let combo_w = inner_w.clamp(140.0, 320.0);
    let mut select = Select::new(("source_kind", id_salt), &mut kind).width(combo_w);
    for option in SourceKind::ALL {
        select = select.option(option, option.label());
    }
    let kind_resp = select.show(ui);
    layout.register_rect("inspector.source.kind", kind_resp.response.rect);
    if kind_resp.changed {
        if kind == SourceKind::Pwl && spec.pwl.is_empty() {
            spec.pwl = vec![
                ("0".to_owned(), "0".to_owned()),
                (
                    "10n".to_owned(),
                    if is_current_source { "1m" } else { "3.3" }.to_owned(),
                ),
            ];
        }
        // Start from the settings made so far, but keep an expression that the form cannot show.
        if kind == SourceKind::Custom
            && parse_source_value(&spec.custom_raw).kind != SourceKind::Custom
        {
            spec.custom_raw = format_source_value(spec);
        }
        spec.kind = kind;
        if kind != SourceKind::Custom {
            outcome.commit_now = true;
        }
    }

    ui.add_space(4.0);
    if spec.kind != SourceKind::Custom {
        let mut fields_committed = false;
        fields_committed |= source_param_grid(
            ui,
            theme,
            inner_w,
            "DC / AC Bias",
            &mut [
                (
                    &format!("DC Value ({unit})"),
                    &mut spec.dc,
                    if spec.kind == SourceKind::Dc {
                        "0"
                    } else {
                        "(optional)"
                    },
                ),
                ("AC Mag", &mut spec.ac_mag, "(none)"),
                ("AC Phase (°)", &mut spec.ac_phase, "0"),
            ],
        );

        match spec.kind {
            SourceKind::Dc => {}
            SourceKind::Pulse => {
                let p = &mut spec.pulse;
                fields_committed |= source_param_grid(
                    ui,
                    theme,
                    inner_w,
                    "PULSE Parameters",
                    &mut [
                        (&format!("Initial ({unit})"), &mut p.initial, "0"),
                        (&format!("Pulsed ({unit})"), &mut p.pulsed, "3.3"),
                        ("Delay (s)", &mut p.delay, "0"),
                        ("Rise (s)", &mut p.rise, "1n"),
                        ("Fall (s)", &mut p.fall, "1n"),
                        ("On Width (s)", &mut p.width, "50n"),
                        ("Period (s)", &mut p.period, "100n"),
                        ("Cycles", &mut p.ncycles, "(forever)"),
                    ],
                );
            }
            SourceKind::Sine => {
                let s = &mut spec.sine;
                fields_committed |= source_param_grid(
                    ui,
                    theme,
                    inner_w,
                    "SINE Parameters",
                    &mut [
                        (&format!("Offset ({unit})"), &mut s.offset, "0"),
                        (&format!("Amplitude ({unit})"), &mut s.amplitude, "1"),
                        ("Freq (Hz)", &mut s.freq, "1k"),
                        ("Delay (s)", &mut s.delay, "0"),
                        ("Damping (1/s)", &mut s.theta, "0"),
                        ("Phase (°)", &mut s.phase, "0"),
                    ],
                );
            }
            SourceKind::Exp => {
                let e = &mut spec.exp;
                fields_committed |= source_param_grid(
                    ui,
                    theme,
                    inner_w,
                    "EXP Parameters",
                    &mut [
                        (&format!("Initial ({unit})"), &mut e.v1, "0"),
                        (&format!("Pulsed ({unit})"), &mut e.v2, "3.3"),
                        ("Rise Delay (s)", &mut e.td1, "0"),
                        ("Rise Tau (s)", &mut e.tau1, "1u"),
                        ("Fall Delay (s)", &mut e.td2, "5u"),
                        ("Fall Tau (s)", &mut e.tau2, "2u"),
                    ],
                );
            }
            SourceKind::Pwl => {
                ui.label(muted_caption("PWL (Time, Value) Pairs", theme));
                let mut remove_row: Option<usize> = None;
                let can_remove_pwl = spec.pwl.len() > 1;
                let margin_x =
                    f32::from(crate::style::INPUT_MARGIN.left + crate::style::INPUT_MARGIN.right)
                        + 4.0;
                let pair_w = ((inner_w - 44.0 - 2.0 * margin_x) / 2.0).max(48.0);
                for (i, (t, v)) in spec.pwl.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.set_max_width(inner_w);
                        let r0 = ui
                            .add(
                                TextEdit::singleline(t)
                                    .margin(crate::style::INPUT_MARGIN)
                                    .hint_text("time")
                                    .desired_width(pair_w),
                            )
                            .accept_set_value(ui, t);
                        let r1 = ui
                            .add(
                                TextEdit::singleline(v)
                                    .margin(crate::style::INPUT_MARGIN)
                                    .hint_text(unit)
                                    .desired_width(pair_w),
                            )
                            .accept_set_value(ui, v);
                        if check_field_commit(ui, &r0) || check_field_commit(ui, &r1) {
                            fields_committed = true;
                        }
                        if can_remove_pwl
                            && icon_button(
                                ui,
                                IconId::Trash,
                                "Remove PWL point",
                                theme.text_muted,
                                true,
                            )
                            .clicked()
                        {
                            remove_row = Some(i);
                        }
                    });
                }
                if let Some(rm) = remove_row {
                    spec.pwl.remove(rm);
                    fields_committed = true;
                }
                if ui.small_button("+ Add Point").clicked() {
                    spec.pwl.push((String::new(), String::new()));
                }
            }
            SourceKind::Sffm => {
                let s = &mut spec.sffm;
                fields_committed |= source_param_grid(
                    ui,
                    theme,
                    inner_w,
                    "SFFM Parameters",
                    &mut [
                        (&format!("Offset ({unit})"), &mut s.offset, "0"),
                        (&format!("Amplitude ({unit})"), &mut s.amplitude, "1"),
                        ("Carrier (Hz)", &mut s.carrier_freq, "1Meg"),
                        ("Mod Index", &mut s.mod_index, "1"),
                        ("Signal (Hz)", &mut s.signal_freq, "10k"),
                    ],
                );
            }
            SourceKind::Custom => {}
        }
        outcome.commit_now |= fields_committed;
    } else {
        ui.label(muted_caption(
            if line_below {
                "Write the expression in the SPICE line below."
            } else {
                "Edit expression directly in Properties below."
            },
            theme,
        ));
    }

    let formatted = format_source_value(spec);
    if !line_below && !formatted.is_empty() {
        ui.add(
            egui::Label::new(
                RichText::new(format!("SPICE: {formatted}"))
                    .monospace()
                    .small()
                    .color(theme.text_muted),
            )
            .wrap(),
        );
    }
    outcome
}

/// The SPICE line of a source as an editable field. The form follows a typed line when the field is
/// left, so a line that is half written does not change the form.
pub(crate) fn show_source_line(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    spec: &mut SourceSpec,
    line: &mut Option<String>,
) {
    ui.label(muted_caption("SPICE", theme));
    let mut text = line.clone().unwrap_or_else(|| format_source_value(spec));
    let margin_x =
        f32::from(crate::style::INPUT_MARGIN.left + crate::style::INPUT_MARGIN.right) + 4.0;
    // Wraps a long line; Enter belongs to the dialog.
    let field = ui
        .add(
            TextEdit::multiline(&mut text)
                .font(egui::TextStyle::Monospace)
                .margin(crate::style::INPUT_MARGIN)
                .return_key(None)
                .desired_rows(1)
                .desired_width((ui.available_width() - margin_x).max(80.0)),
        )
        .accept_set_value(ui, &mut text);
    layout.register_rect("modal.source.line", field.rect);
    if field.changed() {
        *line = Some(text.clone());
    }
    if line.is_some() && field.commits(ui) {
        *spec = parse_source_value(&text);
    }
}

/// The value to apply: the line as it was typed, or the one the form writes.
#[must_use]
pub(crate) fn source_line_value(spec: &SourceSpec, line: Option<&str>) -> String {
    match line.map(str::trim) {
        Some(typed) if !typed.is_empty() => typed.to_owned(),
        _ => format_source_value(spec),
    }
}

/// Render the structured source configurator inside the Inspector for `vsource` or `isource`.
pub(crate) fn show_source_editor(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    ctx: SourceEditorTarget<'_>,
) {
    let SourceEditorTarget {
        instance_idx,
        target,
        current_value,
        is_current_source,
        panel_width,
    } = ctx;
    let tab_id = ui_state.active_tab_id;
    let needs_sync = ui_state.source_editor_draft.as_ref().is_none_or(|d| {
        d.tab_id != tab_id || d.instance_idx != instance_idx || d.synced_raw != current_value
    });
    if needs_sync {
        ui_state.source_editor_draft = Some(SourceEditorDraft {
            tab_id,
            instance_idx,
            synced_raw: current_value.to_owned(),
            spec: parse_source_value(current_value),
        });
    }

    ui.separator();
    ui.label(section_heading("Source Setup", theme));
    let Some(mut draft) = ui_state.source_editor_draft.clone() else {
        return;
    };
    let outcome = show_source_spec_form(
        ui,
        theme,
        layout,
        &mut draft.spec,
        SourceFormOptions {
            is_current_source,
            max_width: panel_width,
            line_below: false,
        },
        (tab_id, instance_idx),
    );
    if let Some(val) = outcome.preset_value {
        apply_source_value(ui_state, target, instance_idx, val.to_owned());
        return;
    }

    let mut commit_now = outcome.commit_now;
    let formatted = format_source_value(&draft.spec);
    let dirty = formatted != current_value && draft.spec.kind != SourceKind::Custom;
    if dirty {
        let apply = ui.small_button("Apply Source Settings");
        layout.register_rect("inspector.source.apply", apply.rect);
        if apply.clicked() {
            commit_now = true;
        }
    }

    if commit_now && formatted != current_value {
        apply_source_value(ui_state, target, instance_idx, formatted);
    } else {
        ui_state.source_editor_draft = Some(draft);
    }
}

fn apply_source_value(
    ui_state: &mut LunarSchemUi,
    target: &Value,
    instance_idx: usize,
    formatted: String,
) {
    ui_state
        .inspector_prop_drafts
        .insert("value".to_owned(), formatted.clone());
    ui_state.source_editor_draft = Some(SourceEditorDraft {
        tab_id: ui_state.active_tab_id,
        instance_idx,
        synced_raw: formatted.clone(),
        spec: parse_source_value(&formatted),
    });
    let _ = ui_state.set_property(target.clone(), "value", &formatted);
}

fn check_field_commit(ui: &egui::Ui, resp: &egui::Response) -> bool {
    let escape = ui.input(|i| i.key_pressed(Key::Escape));
    if escape {
        return false;
    }
    let enter = resp.has_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if enter {
        resp.surrender_focus();
    }
    resp.commits(ui) || enter
}

fn source_param_grid(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    max_width: f32,
    heading: &str,
    fields: &mut [(&str, &mut String, &str)],
) -> bool {
    let mut committed = false;
    ui.label(muted_caption(heading, theme));
    let avail = ui.available_width().min(max_width);
    let cols = if avail >= 230.0 { 2 } else { 1 };
    let gap = ui.spacing().item_spacing.x.max(6.0);
    let col_w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).max(88.0);
    let margin_x =
        f32::from(crate::style::INPUT_MARGIN.left + crate::style::INPUT_MARGIN.right) + 4.0;
    let edit_w = (col_w - margin_x).max(48.0);

    for row in fields.chunks_mut(cols) {
        ui.horizontal(|ui| {
            for (label, value, hint) in row.iter_mut() {
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(RichText::new(*label).small().color(theme.text_muted));
                    let resp = ui
                        .add(
                            TextEdit::singleline(*value)
                                .margin(crate::style::INPUT_MARGIN)
                                .hint_text(*hint)
                                .desired_width(edit_w),
                        )
                        .accept_set_value(ui, *value);
                    if check_field_commit(ui, &resp) {
                        committed = true;
                    }
                });
            }
        });
    }
    committed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_dc_ac_and_pulse_sources() {
        let dc = parse_source_value("3.3");
        assert_eq!(dc.kind, SourceKind::Dc);
        assert_eq!(dc.dc, "3.3");
        assert_eq!(format_source_value(&dc), "3.3");

        let pulse = parse_source_value("pulse(0 3.3 0 1n 1n 50n 100n)");
        assert_eq!(pulse.kind, SourceKind::Pulse);
        assert_eq!(pulse.pulse.pulsed, "3.3");
        assert_eq!(pulse.pulse.period, "100n");
        assert_eq!(format_source_value(&pulse), "pulse(0 3.3 0 1n 1n 50n 100n)");

        let combo = parse_source_value("dc 0 ac 1 pulse(0 1 0 1n 1n 5u 10u)");
        assert_eq!(combo.kind, SourceKind::Pulse);
        assert_eq!(combo.dc, "0");
        assert_eq!(combo.ac_mag, "1");
        assert_eq!(
            format_source_value(&combo),
            "dc 0 ac 1 pulse(0 1 0 1n 1n 5u 10u)"
        );
    }

    #[test]
    fn parses_sine_exp_pwl_sffm_and_preserves_custom() {
        let sine = parse_source_value("SIN(1.2 0.5 10Meg)");
        assert_eq!(sine.kind, SourceKind::Sine);
        assert_eq!(sine.sine.freq, "10Meg");
        assert_eq!(format_source_value(&sine), "sin(1.2 0.5 10Meg)");

        let exp = parse_source_value("exp(0 5 1n 2n 10n 3n)");
        assert_eq!(exp.kind, SourceKind::Exp);
        assert_eq!(format_source_value(&exp), "exp(0 5 1n 2n 10n 3n)");

        let pwl = parse_source_value("pwl(0 0 10n 3.3 50n 0)");
        assert_eq!(pwl.kind, SourceKind::Pwl);
        assert_eq!(pwl.pwl.len(), 3);
        assert_eq!(format_source_value(&pwl), "pwl(0 0 10n 3.3 50n 0)");

        let sffm = parse_source_value("sffm(0 1 1Meg 2 10k)");
        assert_eq!(sffm.kind, SourceKind::Sffm);
        assert_eq!(format_source_value(&sffm), "sffm(0 1 1Meg 2 10k)");

        let custom = parse_source_value("trnoise(1m 1u 0 0)");
        assert_eq!(custom.kind, SourceKind::Custom);
        assert_eq!(format_source_value(&custom), "trnoise(1m 1u 0 0)");
    }
}
