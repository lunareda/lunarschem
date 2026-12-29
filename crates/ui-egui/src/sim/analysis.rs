// SPDX-License-Identifier: GPL-3.0-or-later
//! Two-way SPICE analysis directive parser/formatter, smart analysis detection,
//! sampling warnings, and state types for the Simulation Command & Source popups.

use std::fmt::Write as _;

use lunarschem_core::{Document, Instance, SymbolResolver, resolve_instance_symbol};
use lunarschem_sim::control::first_control_analysis;
use lunarschem_sim::extmodel::testbench::parse_spice_number;
use lunarschem_sim::{AcSweepKind, format_spice_eng};

use crate::inspector::source::{SourceKind, SourceSpec, parse_source_value};

/// Active tab inside the Simulation Command / SPICE Directive popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectiveDialogTab {
    SimCommand,
    SpiceDirective,
}

/// Supported top-level SPICE analysis types in the Simulation Command tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalysisKind {
    Tran,
    Ac,
    Dc,
    Op,
    Noise,
}

impl AnalysisKind {
    pub const ALL: [Self; 5] = [Self::Tran, Self::Ac, Self::Dc, Self::Op, Self::Noise];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tran => "Transient",
            Self::Ac => "AC Analysis",
            Self::Dc => "DC Sweep",
            Self::Op => "DC op pnt",
            Self::Noise => "Noise",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranSpec {
    pub stop: String,
    pub step: String,
    pub start: String,
    pub max_step: String,
    pub uic: bool,
}

impl Default for TranSpec {
    fn default() -> Self {
        Self {
            stop: "5m".to_owned(),
            step: String::new(),
            start: String::new(),
            max_step: String::new(),
            uic: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcSpec {
    pub sweep: AcSweepKind,
    pub points: String,
    pub f_start: String,
    pub f_stop: String,
}

impl Default for AcSpec {
    fn default() -> Self {
        Self {
            sweep: AcSweepKind::Dec,
            points: "20".to_owned(),
            f_start: "1".to_owned(),
            f_stop: "10Meg".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DcSpec {
    pub source: String,
    pub start: String,
    pub stop: String,
    pub step: String,
    pub source2: String,
    pub start2: String,
    pub stop2: String,
    pub step2: String,
}

impl Default for DcSpec {
    fn default() -> Self {
        Self {
            source: "V1".to_owned(),
            start: "0".to_owned(),
            stop: "5".to_owned(),
            step: "0.1".to_owned(),
            source2: String::new(),
            start2: String::new(),
            stop2: String::new(),
            step2: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoiseSpec {
    pub output: String,
    pub ref_node: String,
    pub input_src: String,
    pub sweep: AcSweepKind,
    pub points: String,
    pub f_start: String,
    pub f_stop: String,
}

impl Default for NoiseSpec {
    fn default() -> Self {
        Self {
            output: "out".to_owned(),
            ref_node: String::new(),
            input_src: "V1".to_owned(),
            sweep: AcSweepKind::Dec,
            points: "20".to_owned(),
            f_start: "1".to_owned(),
            f_stop: "10Meg".to_owned(),
        }
    }
}

/// Structured representation of a SPICE simulation command plus preserved companion lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisSpec {
    pub kind: AnalysisKind,
    pub tran: TranSpec,
    pub ac: AcSpec,
    pub dc: DcSpec,
    pub noise: NoiseSpec,
    pub extra_lines: String,
}

impl Default for AnalysisSpec {
    fn default() -> Self {
        Self {
            kind: AnalysisKind::Tran,
            tran: TranSpec::default(),
            ac: AcSpec::default(),
            dc: DcSpec::default(),
            noise: NoiseSpec::default(),
            extra_lines: String::new(),
        }
    }
}

/// An existing schematic `netlist_commands` instance carrying an analysis directive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedDirective {
    pub instance_idx: usize,
    pub primary_line: String,
    pub raw_value: String,
}

/// Modal/sheet state for editing or placing a Simulation Command or SPICE Directive.
#[derive(Debug, Clone)]
pub struct DirectiveDialogState {
    pub target_instance: Option<usize>,
    pub tab: DirectiveDialogTab,
    pub spec: AnalysisSpec,
    pub free_text: String,
    pub show_extra_lines: bool,
    pub error: Option<String>,
    pub multiline_focused: bool,
}

impl DirectiveDialogState {
    #[must_use]
    pub fn from_raw(target_instance: Option<usize>, raw: &str, default_dc_source: &str) -> Self {
        let mut spec = parse_directive_text(raw);
        if spec.dc.source == "V1" && !default_dc_source.is_empty() {
            spec.dc.source = default_dc_source.to_owned();
        }
        if spec.noise.input_src == "V1" && !default_dc_source.is_empty() {
            spec.noise.input_src = default_dc_source.to_owned();
        }
        let has_analysis = contains_analysis_directive(raw);
        let tab = if target_instance.is_some() && !raw.trim().is_empty() && !has_analysis {
            DirectiveDialogTab::SpiceDirective
        } else {
            DirectiveDialogTab::SimCommand
        };
        let free_text = if raw.trim().is_empty() {
            format_directive_text(&spec)
        } else {
            raw.to_owned()
        };
        let show_extra_lines = !spec.extra_lines.trim().is_empty();
        Self {
            target_instance,
            tab,
            spec,
            free_text,
            show_extra_lines,
            error: None,
            multiline_focused: false,
        }
    }

    #[must_use]
    pub fn from_suggestion(
        target_instance: Option<usize>,
        mut spec: AnalysisSpec,
        default_dc_source: &str,
    ) -> Self {
        if spec.dc.source == "V1" && !default_dc_source.is_empty() {
            spec.dc.source = default_dc_source.to_owned();
        }
        let free_text = format_directive_text(&spec);
        let show_extra_lines = !spec.extra_lines.trim().is_empty();
        Self {
            target_instance,
            tab: DirectiveDialogTab::SimCommand,
            spec,
            free_text,
            show_extra_lines,
            error: None,
            multiline_focused: false,
        }
    }
}

/// Modal/sheet state for editing a voltage or current source waveform.
#[derive(Debug, Clone)]
pub struct SourceDialogState {
    pub instance_idx: usize,
    pub is_current_source: bool,
    pub instance_name: String,
    pub spec: SourceSpec,
    /// The SPICE line as it was opened or typed. It is applied as it stands; `None` once a field
    /// of the form was changed, and the line is then written from `spec`.
    pub line: Option<String>,
}

/// Return `true` when `inst` resolves to a SPICE directive (`type=netlist_commands`).
#[must_use]
pub fn is_netlist_command_instance(inst: &Instance, resolver: &dyn SymbolResolver) -> bool {
    let sym = resolve_instance_symbol(inst, resolver);
    sym.and_then(|s| s.props.get("type"))
        .is_some_and(|t| t.trim() == "netlist_commands")
}

/// Whether `inst` is a block of SPICE text the directive editor can edit: a `netlist_commands`
/// symbol whose netlist line is its `value` property (xschem's `code.sym`, `code_shown.sym`).
/// A parameterised helper of the same type, such as a PDK's `corner.sym` (format
/// `.lib ... @corner`), has no such text and is edited as a component instead (issue #14).
#[must_use]
pub fn is_directive_text_instance(inst: &Instance, resolver: &dyn SymbolResolver) -> bool {
    if !is_netlist_command_instance(inst, resolver) {
        return false;
    }
    if inst.props.get("value").is_some() {
        return true;
    }
    let sym = resolve_instance_symbol(inst, resolver);
    let format = inst
        .props
        .get("format")
        .or_else(|| sym.and_then(|s| s.props.get("format")));
    // Without a format the netlister writes `value`, so that is the text too.
    format.is_none_or(|f| f.contains("@value"))
}

/// Return `Some(false)` for voltage sources, `Some(true)` for current sources, or `None`.
#[must_use]
pub fn is_source_instance(inst: &Instance, resolver: &dyn SymbolResolver) -> Option<bool> {
    let sym = resolve_instance_symbol(inst, resolver);
    let sym_type = sym
        .and_then(|s| s.props.get("type"))
        .map(|s| s.trim().to_ascii_lowercase());
    let lower = inst.symbol.to_ascii_lowercase();
    if sym_type.as_deref() == Some("isource")
        || lower.ends_with("isource.sym")
        || lower.ends_with("isource.lsym")
    {
        return Some(true);
    }
    if sym_type.as_deref() == Some("vsource")
        || lower.ends_with("vsource.sym")
        || lower.ends_with("vsource.lsym")
    {
        return Some(false);
    }
    None
}

/// True when `raw` contains at least one SPICE analysis card (`.tran`, `.ac`, `.dc`, `.op`, `.noise`, `.tf`).
#[must_use]
pub fn contains_analysis_directive(raw: &str) -> bool {
    analysis_card(raw).is_some()
}

/// The first card of `raw` that names an analysis.
fn analysis_card(raw: &str) -> Option<&str> {
    raw.lines().map(str::trim).find(|line| {
        let head = line.split_ascii_whitespace().next().unwrap_or("");
        matches!(
            head.to_ascii_lowercase().as_str(),
            ".tran" | ".ac" | ".dc" | ".op" | ".noise" | ".tf"
        )
    })
}

/// Find the block of `doc` that names its analysis, if one does: as a card such as `.tran`, or
/// else as a command of a control block, which Run simulates as it is written.
#[must_use]
pub fn detect_schematic_analysis(
    doc: &Document,
    resolver: &dyn SymbolResolver,
) -> Option<DetectedDirective> {
    let Document::Schematic(sch) = doc else {
        return None;
    };
    let find = |line_of: fn(&str) -> Option<&str>| {
        sch.instances.iter().enumerate().find_map(|(idx, inst)| {
            let raw = inst.props.get("value")?;
            let line = line_of(raw)?;
            is_netlist_command_instance(inst, resolver).then(|| DetectedDirective {
                instance_idx: idx,
                primary_line: line.to_owned(),
                raw_value: raw.to_owned(),
            })
        })
    };
    find(analysis_card).or_else(|| find(first_control_analysis))
}

/// List independent voltage/current source instance names on the active schematic.
#[must_use]
pub fn list_schematic_sources(doc: &Document, resolver: &dyn SymbolResolver) -> Vec<String> {
    let Document::Schematic(sch) = doc else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for inst in &sch.instances {
        if is_source_instance(inst, resolver).is_some()
            && let Some(name) = inst.instance_name()
        {
            names.push(name.to_owned());
        }
    }
    names
}

/// Suggest an initial analysis when running a schematic that has no SPICE directive yet.
///
/// Returns `None` for pure DC circuits so single-click `.op` runs immediately without prompting.
#[must_use]
pub fn suggest_smart_analysis(
    doc: &Document,
    resolver: &dyn SymbolResolver,
) -> Option<AnalysisSpec> {
    let Document::Schematic(sch) = doc else {
        return None;
    };

    let mut saw_ac = false;
    for inst in &sch.instances {
        if is_source_instance(inst, resolver).is_none() {
            continue;
        }
        let val = inst.props.get("value").unwrap_or("");
        let parsed = parse_source_value(val);
        match parsed.kind {
            SourceKind::Sine => {
                let mut spec = AnalysisSpec {
                    kind: AnalysisKind::Tran,
                    ..AnalysisSpec::default()
                };
                if let Some(f) = parse_spice_number(&parsed.sine.freq)
                    && f.is_finite()
                    && f > 0.0
                {
                    let period = 1.0 / f;
                    spec.tran.stop = format_spice_eng(5.0 * period);
                    spec.tran.max_step = format_spice_eng(period / 40.0);
                    spec.tran.step = spec.tran.max_step.clone();
                } else {
                    spec.tran.stop = "5m".to_owned();
                    spec.tran.step = "10u".to_owned();
                }
                return Some(spec);
            }
            SourceKind::Pulse => {
                let mut spec = AnalysisSpec {
                    kind: AnalysisKind::Tran,
                    ..AnalysisSpec::default()
                };
                if let Some(per) = parse_spice_number(&parsed.pulse.period)
                    && per.is_finite()
                    && per > 0.0
                {
                    spec.tran.stop = format_spice_eng(3.0 * per);
                    spec.tran.max_step = format_spice_eng(per / 40.0);
                    spec.tran.step = spec.tran.max_step.clone();
                } else {
                    spec.tran.stop = "5m".to_owned();
                }
                return Some(spec);
            }
            SourceKind::Exp => {
                let mut spec = AnalysisSpec {
                    kind: AnalysisKind::Tran,
                    ..AnalysisSpec::default()
                };
                let td2 = parse_spice_number(&parsed.exp.td2).unwrap_or(5e-3);
                let tau2 = parse_spice_number(&parsed.exp.tau2).unwrap_or(2e-3);
                let stop = (td2 + 4.0 * tau2).max(1e-6);
                spec.tran.stop = format_spice_eng(stop);
                return Some(spec);
            }
            SourceKind::Pwl => {
                let mut spec = AnalysisSpec {
                    kind: AnalysisKind::Tran,
                    ..AnalysisSpec::default()
                };
                let last_t = parsed
                    .pwl
                    .last()
                    .and_then(|(t, _)| parse_spice_number(t))
                    .filter(|t| t.is_finite() && *t > 0.0)
                    .unwrap_or(5e-3);
                spec.tran.stop = format_spice_eng(last_t);
                return Some(spec);
            }
            SourceKind::Sffm => {
                let mut spec = AnalysisSpec {
                    kind: AnalysisKind::Tran,
                    ..AnalysisSpec::default()
                };
                if let Some(fsig) = parse_spice_number(&parsed.sffm.signal_freq)
                    && fsig.is_finite()
                    && fsig > 0.0
                {
                    spec.tran.stop = format_spice_eng(2.0 / fsig);
                }
                return Some(spec);
            }
            SourceKind::Dc | SourceKind::Custom => {
                if !parsed.ac_mag.trim().is_empty() {
                    saw_ac = true;
                }
            }
        }
    }

    if saw_ac {
        return Some(AnalysisSpec {
            kind: AnalysisKind::Ac,
            ..AnalysisSpec::default()
        });
    }
    None
}

/// A run with more time points than this is slow to simulate and to draw.
const MANY_POINTS: f64 = 100_000.0;
/// Time points that ngspice makes for each period of a pulse source, about.
const POINTS_PER_PULSE: f64 = 40.0;

/// Inspect `tran` against schematic sources and point budgets to warn about jagged or huge runs.
#[must_use]
pub fn analyze_tran_warnings(
    tran: &TranSpec,
    doc: &Document,
    resolver: &dyn SymbolResolver,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let Some(tstop) = parse_spice_number(&tran.stop).filter(|v| v.is_finite() && *v > 0.0) else {
        return warnings;
    };

    let tstart = parse_spice_number(&tran.start)
        .filter(|v| v.is_finite() && *v >= 0.0 && *v < tstop)
        .unwrap_or(0.0);
    let span = (tstop - tstart).max(1e-18);

    let max_step_val = parse_spice_number(&tran.max_step).filter(|v| v.is_finite() && *v > 0.0);
    let step_val = parse_spice_number(&tran.step).filter(|v| v.is_finite() && *v > 0.0);
    let effective_step = match (max_step_val, step_val) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => tstop / 1000.0,
    };
    let est_points = span / effective_step;
    if est_points > MANY_POINTS {
        warnings.push(format!(
            "Estimated ~{} points over this window may run slowly; increase Max Timestep or shorten Stop Time.",
            format_count(est_points)
        ));
    }

    if let Document::Schematic(sch) = doc {
        for inst in &sch.instances {
            if is_source_instance(inst, resolver).is_none() {
                continue;
            }
            let src_name = inst.instance_name().unwrap_or("source");
            let parsed = parse_source_value(inst.props.get("value").unwrap_or(""));
            if parsed.kind == SourceKind::Sine
                && let Some(freq) = parse_spice_number(&parsed.sine.freq)
                && freq.is_finite()
                && freq > 0.0
            {
                let period = 1.0 / freq;
                let max_needed = period / 20.0;
                let rec = format_spice_eng(period / 30.0);
                let coarse_default = max_step_val.is_none() && (tstop / 200.0) > max_needed;
                let coarse_tmax = max_step_val.is_some_and(|m| m > max_needed);
                // No advice that would make the run too large.
                let fits = span / (period / 30.0) <= MANY_POINTS;
                if fits && (coarse_default || coarse_tmax) {
                    warnings.push(format!(
                        "{src_name} is a {} Hz sine wave (period {}); set Max Timestep <= {rec} for a smooth sinusoid.",
                        parsed.sine.freq.trim(),
                        format_spice_eng(period),
                    ));
                }
            } else if parsed.kind == SourceKind::Pulse
                && let Some(period) = parse_spice_number(&parsed.pulse.period)
                && period.is_finite()
                && period > 0.0
            {
                // ngspice puts time points on every edge by itself, so the step needs no advice.
                // They make a long run of a fast clock large, whatever the step is.
                let periods = tstop / period;
                if periods * POINTS_PER_PULSE > MANY_POINTS {
                    warnings.push(format!(
                        "{src_name} repeats every {}, about {} times until Stop Time; this may run slowly. Shorten Stop Time.",
                        format_spice_eng(period),
                        format_count(periods),
                    ));
                }
            }
        }
    }

    warnings
}

fn format_count(n: f64) -> String {
    if n >= 1e6 {
        format!("{:.1}M", n / 1e6)
    } else if n >= 1e3 {
        format!("{:.0}k", n / 1e3)
    } else {
        format!("{n:.0}")
    }
}

/// Parse a SPICE directive block into the primary structured command plus extra lines.
#[must_use]
pub fn parse_directive_text(raw: &str) -> AnalysisSpec {
    let mut spec = AnalysisSpec::default();
    let mut found_primary = false;
    let mut extra = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !found_primary && parse_primary_analysis_line(trimmed, &mut spec) {
            found_primary = true;
        } else {
            extra.push(trimmed.to_owned());
        }
    }
    spec.extra_lines = extra.join("\n");
    spec
}

fn parse_primary_analysis_line(trimmed: &str, spec: &mut AnalysisSpec) -> bool {
    let tokens: Vec<&str> = trimmed.split_ascii_whitespace().collect();
    let Some(cmd) = tokens.first() else {
        return false;
    };
    let lower = cmd.to_ascii_lowercase();
    let args = tokens.get(1..).unwrap_or(&[]);

    match lower.as_str() {
        ".tran" => {
            spec.kind = AnalysisKind::Tran;
            let mut uic = false;
            let mut num = Vec::new();
            for &tok in args {
                if tok.eq_ignore_ascii_case("uic") {
                    uic = true;
                } else {
                    num.push(tok);
                }
            }
            let mut tran = TranSpec {
                stop: String::new(),
                step: String::new(),
                start: String::new(),
                max_step: String::new(),
                uic,
            };
            match num.as_slice() {
                [] => tran.stop = "5m".to_owned(),
                [stop] => tran.stop = (*stop).to_owned(),
                [step, stop] => {
                    tran.step = (*step).to_owned();
                    tran.stop = (*stop).to_owned();
                }
                [step, stop, start] => {
                    tran.step = (*step).to_owned();
                    tran.stop = (*stop).to_owned();
                    if *start != "0" {
                        tran.start = (*start).to_owned();
                    }
                }
                [step, stop, start, max_step, ..] => {
                    tran.step = (*step).to_owned();
                    tran.stop = (*stop).to_owned();
                    if *start != "0" {
                        tran.start = (*start).to_owned();
                    }
                    tran.max_step = (*max_step).to_owned();
                }
            }
            spec.tran = tran;
            true
        }
        ".ac" => {
            spec.kind = AnalysisKind::Ac;
            if let Some(sweep_tok) = args.first() {
                spec.ac.sweep = parse_ac_sweep(sweep_tok);
            }
            if let Some(pts) = args.get(1) {
                spec.ac.points = (*pts).to_owned();
            }
            if let Some(fstart) = args.get(2) {
                spec.ac.f_start = (*fstart).to_owned();
            }
            if let Some(fstop) = args.get(3) {
                spec.ac.f_stop = (*fstop).to_owned();
            }
            true
        }
        ".dc" => {
            spec.kind = AnalysisKind::Dc;
            if let Some(s) = args.first() {
                spec.dc.source = (*s).to_owned();
            }
            if let Some(s) = args.get(1) {
                spec.dc.start = (*s).to_owned();
            }
            if let Some(s) = args.get(2) {
                spec.dc.stop = (*s).to_owned();
            }
            if let Some(s) = args.get(3) {
                spec.dc.step = (*s).to_owned();
            }
            if let Some(s2) = args.get(4) {
                spec.dc.source2 = (*s2).to_owned();
            }
            if let Some(s2) = args.get(5) {
                spec.dc.start2 = (*s2).to_owned();
            }
            if let Some(s2) = args.get(6) {
                spec.dc.stop2 = (*s2).to_owned();
            }
            if let Some(s2) = args.get(7) {
                spec.dc.step2 = (*s2).to_owned();
            }
            true
        }
        ".op" => {
            spec.kind = AnalysisKind::Op;
            true
        }
        ".noise" => {
            spec.kind = AnalysisKind::Noise;
            if let Some(out_tok) = args.first() {
                let (out, ref_node) = parse_noise_output(out_tok);
                spec.noise.output = out;
                spec.noise.ref_node = ref_node;
            }
            if let Some(src) = args.get(1) {
                spec.noise.input_src = (*src).to_owned();
            }
            if let Some(sweep_tok) = args.get(2) {
                spec.noise.sweep = parse_ac_sweep(sweep_tok);
            }
            if let Some(pts) = args.get(3) {
                spec.noise.points = (*pts).to_owned();
            }
            if let Some(fstart) = args.get(4) {
                spec.noise.f_start = (*fstart).to_owned();
            }
            if let Some(fstop) = args.get(5) {
                spec.noise.f_stop = (*fstop).to_owned();
            }
            true
        }
        _ => false,
    }
}

fn parse_ac_sweep(tok: &str) -> AcSweepKind {
    match tok.trim().to_ascii_lowercase().as_str() {
        "oct" => AcSweepKind::Oct,
        "lin" => AcSweepKind::Lin,
        _ => AcSweepKind::Dec,
    }
}

fn parse_noise_output(tok: &str) -> (String, String) {
    let trimmed = tok.trim();
    if let Some(inner) = trimmed
        .strip_prefix("v(")
        .or_else(|| trimmed.strip_prefix("V("))
        .and_then(|s| s.strip_suffix(')'))
    {
        if let Some((a, b)) = inner.split_once(',') {
            return (a.trim().to_owned(), b.trim().to_owned());
        }
        return (inner.trim().to_owned(), String::new());
    }
    (trimmed.to_owned(), String::new())
}

/// Format an [`AnalysisSpec`] cleanly back into SPICE directive text.
#[must_use]
pub fn format_directive_text(spec: &AnalysisSpec) -> String {
    let mut primary = match spec.kind {
        AnalysisKind::Tran => format_tran_card(&spec.tran),
        AnalysisKind::Ac => format!(
            ".ac {} {} {} {}",
            spec.ac.sweep.as_spice_keyword(),
            non_empty_or(&spec.ac.points, "20"),
            non_empty_or(&spec.ac.f_start, "1"),
            non_empty_or(&spec.ac.f_stop, "10Meg"),
        ),
        AnalysisKind::Dc => {
            let mut card = format!(
                ".dc {} {} {} {}",
                non_empty_or(&spec.dc.source, "V1"),
                non_empty_or(&spec.dc.start, "0"),
                non_empty_or(&spec.dc.stop, "5"),
                non_empty_or(&spec.dc.step, "0.1"),
            );
            let s2 = spec.dc.source2.trim();
            if !s2.is_empty()
                && !spec.dc.start2.trim().is_empty()
                && !spec.dc.stop2.trim().is_empty()
                && !spec.dc.step2.trim().is_empty()
            {
                let _ = write!(
                    card,
                    " {s2} {} {} {}",
                    spec.dc.start2.trim(),
                    spec.dc.stop2.trim(),
                    spec.dc.step2.trim()
                );
            }
            card
        }
        AnalysisKind::Op => ".op".to_owned(),
        AnalysisKind::Noise => {
            let out_node = non_empty_or(&spec.noise.output, "out");
            let out_expr = if out_node.to_ascii_lowercase().starts_with("v(") {
                out_node.to_owned()
            } else if spec.noise.ref_node.trim().is_empty() {
                format!("v({out_node})")
            } else {
                format!("v({out_node},{})", spec.noise.ref_node.trim())
            };
            format!(
                ".noise {out_expr} {} {} {} {} {}",
                non_empty_or(&spec.noise.input_src, "V1"),
                spec.noise.sweep.as_spice_keyword(),
                non_empty_or(&spec.noise.points, "20"),
                non_empty_or(&spec.noise.f_start, "1"),
                non_empty_or(&spec.noise.f_stop, "10Meg"),
            )
        }
    };

    let extra: Vec<&str> = spec
        .extra_lines
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if !extra.is_empty() {
        primary.push('\n');
        primary.push_str(&extra.join("\n"));
    }
    primary
}

/// Effective print step (`TSTEP`) used for a transient command when left empty (`auto`).
#[must_use]
pub fn resolved_tran_step(tran: &TranSpec) -> String {
    let stop = non_empty_or(&tran.stop, "5m");
    let max_step = tran.max_step.trim();
    let explicit_step = tran.step.trim();
    if !explicit_step.is_empty() {
        explicit_step.to_owned()
    } else if !max_step.is_empty() {
        max_step.to_owned()
    } else if let Some(val) = parse_spice_number(stop).filter(|v| v.is_finite() && *v > 0.0) {
        format_spice_eng(val / 1000.0)
    } else {
        "1u".to_owned()
    }
}

fn format_tran_card(tran: &TranSpec) -> String {
    let stop = non_empty_or(&tran.stop, "5m");
    let max_step = tran.max_step.trim();
    let start = tran.start.trim();
    let step = resolved_tran_step(tran);

    let mut card = if !max_step.is_empty() {
        let tstart = if start.is_empty() { "0" } else { start };
        format!(".tran {step} {stop} {tstart} {max_step}")
    } else if !start.is_empty() {
        format!(".tran {step} {stop} {start}")
    } else {
        format!(".tran {step} {stop}")
    };

    if tran.uic {
        card.push_str(" uic");
    }
    card
}

fn non_empty_or<'a>(raw: &'a str, fallback: &'a str) -> &'a str {
    let t = raw.trim();
    if t.is_empty() { fallback } else { t }
}

#[cfg(test)]
mod tests {
    use lunarschem_engine::Session;
    use serde_json::json;

    use super::*;

    fn session_with_vsource(value: &str) -> Session {
        let mut session = Session::new();
        let _ = session.execute(
            "sch.instance.place",
            &json!({
                "symbol": "devices/vsource.sym",
                "pos": [0.0, 0.0],
                "props": { "name": "V2", "value": value },
            }),
        );
        session
    }

    /// Issue #14: a PDK `corner.sym` is `netlist_commands` but carries `corner`, not SPICE text
    /// in `value`, so double-click must open the component editor, not the directive editor.
    #[test]
    fn only_netlist_commands_with_value_text_open_the_directive_editor() {
        let with_symbol = |sym_props: &[(&str, &str)], inst_props: &[(&str, &str)]| {
            let mut symbol = lunarschem_core::Symbol::default();
            for (k, v) in sym_props {
                symbol.props.set(*k, *v);
            }
            let mut props = lunarschem_core::Properties::default();
            for (k, v) in inst_props {
                props.set(*k, *v);
            }
            Instance {
                symbol: "x.sym".to_owned(),
                pos: lunarschem_core::Point::default(),
                rot: lunarschem_core::Rotation::default(),
                flip: false,
                props,
                raw_text: None,
                embedded_symbol: Some(symbol),
                label_offsets: std::collections::BTreeMap::new(),
                hidden_labels: std::collections::BTreeSet::new(),
            }
        };
        let resolver = lunarschem_core::EmptyResolver;
        let corner = with_symbol(
            &[
                ("type", "netlist_commands"),
                (
                    "format",
                    "tcleval(.lib $::SKYWATER_MODELS/sky130.lib.spice @corner )",
                ),
            ],
            &[("name", "CORNER"), ("corner", "tt")],
        );
        assert!(is_netlist_command_instance(&corner, &resolver));
        assert!(!is_directive_text_instance(&corner, &resolver));

        let code = with_symbol(
            &[("type", "netlist_commands"), ("format", "@value")],
            &[("name", "s1"), ("value", ".tran 1u 1m")],
        );
        assert!(is_directive_text_instance(&code, &resolver));
        // No format: the netlister writes `value`.
        let bare = with_symbol(&[("type", "netlist_commands")], &[("name", "s2")]);
        assert!(is_directive_text_instance(&bare, &resolver));
    }

    #[test]
    fn parses_and_formats_tran_with_tmax_and_preserves_extra_lines() {
        let raw = ".tran 10u 1s 0 20u uic\n.model NMOS NMOS(level=1 vto=0.7)\n.param rload=1k";
        let spec = parse_directive_text(raw);
        assert_eq!(spec.kind, AnalysisKind::Tran);
        assert_eq!(spec.tran.step, "10u");
        assert_eq!(spec.tran.stop, "1s");
        assert_eq!(spec.tran.start, "");
        assert_eq!(spec.tran.max_step, "20u");
        assert!(spec.tran.uic);
        assert_eq!(
            spec.extra_lines,
            ".model NMOS NMOS(level=1 vto=0.7)\n.param rload=1k"
        );
        assert_eq!(format_directive_text(&spec), raw);

        // Blank step + explicit Max Timestep derives step and keeps 0 for TSTART.
        let quick = AnalysisSpec {
            kind: AnalysisKind::Tran,
            tran: TranSpec {
                stop: "1s".to_owned(),
                step: String::new(),
                start: String::new(),
                max_step: "25u".to_owned(),
                uic: false,
            },
            ..AnalysisSpec::default()
        };
        assert_eq!(format_directive_text(&quick), ".tran 25u 1s 0 25u");
    }

    #[test]
    fn suggests_smooth_tran_for_sine_and_none_for_dc() {
        let sine = session_with_vsource("sin(0 1 1k)");
        let suggested = suggest_smart_analysis(&sine.document, &sine.resolver());
        assert!(suggested.is_some());
        if let Some(spec) = suggested {
            assert_eq!(spec.kind, AnalysisKind::Tran);
            assert_eq!(spec.tran.stop, "5m");
            assert_eq!(spec.tran.max_step, "25u");
        }

        let dc = session_with_vsource("3.3");
        assert!(suggest_smart_analysis(&dc.document, &dc.resolver()).is_none());
    }

    #[test]
    fn a_control_block_names_the_analysis_unless_a_card_does() {
        let named = |value: &str| {
            let mut session = Session::new();
            let _ = session.execute(
                "sch.instance.place",
                &json!({
                    "symbol": "devices/code_shown.sym",
                    "pos": [0.0, 0.0],
                    "props": { "name": "SPICE", "value": value },
                }),
            );
            detect_schematic_analysis(&session.document, &session.resolver())
                .map(|d| d.primary_line)
        };
        let block = ".control\nsave all\nac dec 20 1 1G\n.endc";
        assert_eq!(named(block).as_deref(), Some("ac dec 20 1 1G"));
        let both = format!("{block}\n.tran 1n 1u");
        assert_eq!(named(&both).as_deref(), Some(".tran 1n 1u"));
        assert_eq!(named(".control\nsave all\n.endc"), None);
    }

    #[test]
    fn warns_when_sine_wave_is_undersampled_in_long_transient() {
        let session = session_with_vsource("sin(0 1 1k)");
        let resolver = session.resolver();

        let bad = TranSpec {
            stop: "1s".to_owned(),
            step: "100u".to_owned(),
            start: String::new(),
            max_step: String::new(),
            uic: false,
        };
        let warnings = analyze_tran_warnings(&bad, &session.document, &resolver);
        assert!(!warnings.is_empty());

        let good = TranSpec {
            stop: "1s".to_owned(),
            step: "25u".to_owned(),
            start: String::new(),
            max_step: "25u".to_owned(),
            uic: false,
        };
        assert!(analyze_tran_warnings(&good, &session.document, &resolver).is_empty());

        let stale_step = TranSpec {
            stop: "5m".to_owned(),
            step: "1n".to_owned(),
            start: String::new(),
            max_step: "20u".to_owned(),
            uic: false,
        };
        assert!(!analyze_tran_warnings(&stale_step, &session.document, &resolver).is_empty());
    }

    /// A clock got the advice of a smaller step, which it does not need, and which made a run that
    /// was far too long larger still.
    #[test]
    fn a_clock_is_warned_about_a_long_run_and_not_about_its_step() {
        let session = session_with_vsource("pulse(0 1.8 10n 0.1n 0.1n 9.9n 20n)");
        let warnings = |stop: &str| {
            let tran = TranSpec {
                stop: stop.to_owned(),
                step: String::new(),
                max_step: String::new(),
                ..TranSpec::default()
            };
            analyze_tran_warnings(&tran, &session.document, &session.resolver())
        };
        assert!(warnings("1.4u").is_empty());
        let long = warnings("5m");
        assert!(long.len() == 1 && long.iter().all(|w| w.contains("Shorten Stop Time")));
    }
}
