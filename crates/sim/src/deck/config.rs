// SPDX-License-Identifier: GPL-3.0-or-later
//! Simulation analysis configuration, batch deck preparation, and safety validation.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::SimError;
use crate::backend::{DEFAULT_TIMEOUT_MS, MAX_DECK_BYTES, MAX_TIMEOUT_MS};
use crate::behavioral::validate_deck_behavioral_safety_and_lines;

const MAX_AC_POINTS: u32 = 100_000;
const MAX_SAVE_SIGNALS: usize = 512;
const MAX_EXTRA_OPTIONS: usize = 64;

/// High-level simulation analysis mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisMode {
    /// Auto-detect analysis cards from schematic directives / `code_shown.sym`.
    #[default]
    Auto,
    Op,
    Dc,
    Ac,
    Tran,
    Custom,
}

/// Frequency sweep spacing for `.ac` analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcSweepKind {
    #[default]
    Dec,
    Oct,
    Lin,
}

impl AcSweepKind {
    #[must_use]
    pub const fn as_spice_keyword(self) -> &'static str {
        match self {
            Self::Dec => "dec",
            Self::Oct => "oct",
            Self::Lin => "lin",
        }
    }
}

/// How ngspice steps a transient analysis (`.options method=`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum IntegrationMethod {
    /// ngspice's own default: accurate, and keeps real ringing.
    #[default]
    #[serde(rename = "trap", alias = "trapezoidal")]
    Trapezoidal,
    /// Damps ringing between time steps; for switching circuits such as converters.
    #[serde(rename = "gear")]
    Gear,
}

impl IntegrationMethod {
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Trapezoidal => "trap",
            Self::Gear => "gear",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "trap" | "trapezoidal" => Some(Self::Trapezoidal),
            "gear" => Some(Self::Gear),
            _ => None,
        }
    }
}

/// ngspice's own `trtol`.
pub const DEFAULT_TRTOL: &str = "7";

/// Parameters for a SPICE `.tran` transient analysis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranConfig {
    pub step: String,
    pub stop: String,
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub max_step: Option<String>,
    #[serde(default)]
    pub uic: bool,
}

/// Parameters for a SPICE `.ac` small-signal frequency sweep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcConfig {
    #[serde(default)]
    pub sweep: AcSweepKind,
    pub points: u32,
    pub f_start: String,
    pub f_stop: String,
}

/// Parameters for a SPICE `.dc` sweep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DcConfig {
    pub source: String,
    pub start: String,
    pub stop: String,
    pub step: String,
}

fn default_true() -> bool {
    true
}

/// User or Quick-Sim simulation settings stored in `Session`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisConfig {
    #[serde(default)]
    pub mode: AnalysisMode,
    #[serde(default)]
    pub tran: Option<TranConfig>,
    #[serde(default)]
    pub ac: Option<AcConfig>,
    #[serde(default)]
    pub dc: Option<DcConfig>,
    #[serde(default)]
    pub custom_directives: Option<String>,
    #[serde(default)]
    pub save_signals: Vec<String>,
    #[serde(default)]
    pub extra_options: Vec<String>,
    #[serde(default = "default_true")]
    pub save_currents: bool,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    /// `None` leaves the choice to the project, and then to ngspice.
    #[serde(default)]
    pub method: Option<IntegrationMethod>,
    /// ngspice's `trtol`, a positive number: smaller takes smaller time steps.
    #[serde(default)]
    pub trtol: Option<String>,
}

impl Default for AnalysisConfig {
    fn default() -> Self {
        Self {
            mode: AnalysisMode::default(),
            tran: None,
            ac: None,
            dc: None,
            custom_directives: None,
            save_signals: Vec::new(),
            extra_options: Vec::new(),
            save_currents: true,
            timeout_ms: None,
            method: None,
            trtol: None,
        }
    }
}

impl AnalysisConfig {
    /// Validate configuration fields without rewriting a deck.
    pub fn validate(&self) -> Result<(), SimError> {
        if let Some(t) = self.timeout_ms
            && !(100..=MAX_TIMEOUT_MS).contains(&t)
        {
            return Err(SimError::InvalidConfig(format!(
                "timeout_ms must be between 100 and {MAX_TIMEOUT_MS}"
            )));
        }
        if self.save_signals.len() > MAX_SAVE_SIGNALS {
            return Err(SimError::LimitExceeded(
                "save_signals exceeds MAX_SAVE_SIGNALS",
            ));
        }
        for sig in &self.save_signals {
            validate_single_line_token("save_signals entry", sig)?;
        }
        if self.extra_options.len() > MAX_EXTRA_OPTIONS {
            return Err(SimError::LimitExceeded(
                "extra_options exceeds MAX_EXTRA_OPTIONS",
            ));
        }
        for opt in &self.extra_options {
            validate_single_line_token("extra_options entry", opt)?;
        }
        if let Some(trtol) = &self.trtol
            && !trtol
                .trim()
                .parse::<f64>()
                .is_ok_and(|v| v.is_finite() && v > 0.0)
        {
            return Err(SimError::InvalidConfig(format!(
                "trtol must be a number above 0, not `{trtol}`"
            )));
        }

        match self.mode {
            AnalysisMode::Auto | AnalysisMode::Op => {}
            AnalysisMode::Tran => {
                let tran = self.tran.as_ref().ok_or_else(|| {
                    SimError::InvalidConfig("tran config required when mode is `tran`".to_owned())
                })?;
                validate_single_line_token("tran.step", &tran.step)?;
                validate_single_line_token("tran.stop", &tran.stop)?;
                if let Some(start) = &tran.start {
                    validate_single_line_token("tran.start", start)?;
                }
                if let Some(max_step) = &tran.max_step {
                    validate_single_line_token("tran.max_step", max_step)?;
                }
            }
            AnalysisMode::Ac => {
                let ac = self.ac.as_ref().ok_or_else(|| {
                    SimError::InvalidConfig("ac config required when mode is `ac`".to_owned())
                })?;
                if ac.points == 0 || ac.points > MAX_AC_POINTS {
                    return Err(SimError::InvalidConfig(format!(
                        "ac.points must be in 1..={MAX_AC_POINTS}"
                    )));
                }
                validate_single_line_token("ac.f_start", &ac.f_start)?;
                validate_single_line_token("ac.f_stop", &ac.f_stop)?;
            }
            AnalysisMode::Dc => {
                let dc = self.dc.as_ref().ok_or_else(|| {
                    SimError::InvalidConfig("dc config required when mode is `dc`".to_owned())
                })?;
                validate_single_line_token("dc.source", &dc.source)?;
                validate_single_line_token("dc.start", &dc.start)?;
                validate_single_line_token("dc.stop", &dc.stop)?;
                validate_single_line_token("dc.step", &dc.step)?;
            }
            AnalysisMode::Custom => {
                let custom = self.custom_directives.as_deref().unwrap_or("").trim();
                if custom.is_empty() {
                    return Err(SimError::InvalidConfig(
                        "custom_directives required when mode is `custom`".to_owned(),
                    ));
                }
                validate_deck_safety(custom)?;
            }
        }
        Ok(())
    }

    /// Effective timeout clamped into `[100, MAX_TIMEOUT_MS]`.
    #[must_use]
    pub fn effective_timeout_ms(&self) -> u64 {
        self.timeout_ms
            .unwrap_or(DEFAULT_TIMEOUT_MS)
            .clamp(100, MAX_TIMEOUT_MS)
    }
}

/// Diagnostic produced while preparing/sanitizing a SPICE deck for batch `ngspice`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrepareDiagnostic {
    pub severity: String,
    pub line: Option<usize>,
    pub message: String,
}

/// Batch-safe SPICE deck ready for `SimBackend` execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreparedDeck {
    pub deck: String,
    pub analysis_summary: String,
    pub diagnostics: Vec<PrepareDiagnostic>,
}

fn is_constant_truthy_condition(cond: &str) -> bool {
    let mut inner = cond.trim();
    while inner.starts_with('(') && inner.ends_with(')') && inner.len() >= 2 {
        inner = inner[1..inner.len() - 1].trim();
    }
    let lower: String = inner
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "" | "true" | "1" | "1=1" | "1==1" | "true=true" | "true==true"
    ) {
        return true;
    }
    lower.parse::<i64>().is_ok_and(|n| n != 0)
}

/// Hard security guard enforced before preparing or executing any SPICE deck.
///
/// Rejects NUL bytes, oversized decks, dangerous `.control` shell/OS commands
/// (`shell`, `system`, `!`, `pipe`, `codeload`, `cshell`, backtick expansion),
/// and unconditionally infinite `.control` loops/jumps (`while true`, `dowhile 1`, `goto`).
pub fn validate_deck_safety(deck: &str) -> Result<(), SimError> {
    validate_deck_safety_with_mode(deck, false)
}

/// Stricter safety guard for `sim-bridge` HTTP workers: rejects all `.control` loop/jump
/// constructs (`while`, `dowhile`, `repeat`, `foreach`, `goto`) in addition to
/// [`validate_deck_safety`] so single-slot bridge locks cannot be held across timeouts.
pub fn validate_bridge_control_safety(deck: &str) -> Result<(), SimError> {
    validate_deck_safety_with_mode(deck, true)
}

fn validate_deck_safety_with_mode(
    deck: &str,
    reject_all_control_loops: bool,
) -> Result<(), SimError> {
    if deck.len() > MAX_DECK_BYTES {
        return Err(SimError::LimitExceeded("SPICE deck exceeds MAX_DECK_BYTES"));
    }
    if deck.contains('\0') {
        return Err(SimError::UnsafeDeck(
            "SPICE deck contains NUL byte".to_owned(),
        ));
    }

    let mut in_control = false;
    for (idx, raw_line) in deck.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') || trimmed.starts_with("//") {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let first_word = lower.split_ascii_whitespace().next().unwrap_or("");
        if first_word == ".control" {
            in_control = true;
            continue;
        }
        if first_word == ".endc" {
            in_control = false;
            continue;
        }
        if !in_control {
            continue;
        }

        if trimmed.contains('`') {
            return Err(SimError::UnsafeDeck(format!(
                "backtick shell command rejected inside .control at line {line_no}"
            )));
        }
        for stmt in trimmed.split(';') {
            let s = stmt.trim();
            if s.is_empty() {
                continue;
            }
            if s.starts_with('!') {
                return Err(SimError::UnsafeDeck(format!(
                    "shell escape `!` rejected inside .control at line {line_no}"
                )));
            }
            let cmd = s
                .split_ascii_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            let rest = s.get(cmd.len()..).unwrap_or("").trim();
            if matches!(
                cmd.as_str(),
                "shell" | "system" | "pipe" | "codeload" | "cshell"
            ) {
                return Err(SimError::UnsafeDeck(format!(
                    "dangerous .control command `{cmd}` rejected at line {line_no}"
                )));
            }
            match cmd.as_str() {
                "goto" => {
                    return Err(SimError::UnsafeDeck(format!(
                        "unbounded .control loop/jump `{cmd}` rejected at line {line_no}"
                    )));
                }
                "while" | "dowhile" => {
                    if reject_all_control_loops || is_constant_truthy_condition(rest) {
                        return Err(SimError::UnsafeDeck(format!(
                            "unbounded .control loop `{s}` rejected at line {line_no}"
                        )));
                    }
                }
                "repeat" => {
                    let count_bad = rest.is_empty()
                        || rest
                            .split_ascii_whitespace()
                            .next()
                            .is_some_and(|tok| tok.parse::<f64>().is_ok_and(|n| n <= 0.0));
                    if reject_all_control_loops || count_bad {
                        return Err(SimError::UnsafeDeck(format!(
                            "unbounded .control loop `{s}` rejected at line {line_no}"
                        )));
                    }
                }
                "foreach" if reject_all_control_loops => {
                    return Err(SimError::UnsafeDeck(format!(
                        "unbounded .control loop `{s}` rejected at line {line_no}"
                    )));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Sanitize `netlist_text` and apply `config` to produce a batch-safe SPICE deck.
pub fn prepare_deck(netlist_text: &str, config: &AnalysisConfig) -> Result<PreparedDeck, SimError> {
    config.validate()?;
    validate_deck_safety(netlist_text)?;

    let override_mode = config.mode != AnalysisMode::Auto;
    let mut diagnostics: Vec<PrepareDiagnostic> = Vec::new();
    let mut body_lines: Vec<String> = Vec::new();
    let mut saw_analysis_card = false;
    let mut in_control = false;

    for (idx, raw_line) in netlist_text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        let first_word = trimmed
            .split_ascii_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();

        if first_word == ".control" {
            in_control = true;
            diagnostics.push(PrepareDiagnostic {
                severity: "warning".to_owned(),
                line: Some(line_no),
                message: "stripped .control block wrapper for batch ngspice execution".to_owned(),
            });
            continue;
        }
        if first_word == ".endc" {
            in_control = false;
            continue;
        }

        if in_control {
            if trimmed.is_empty() || trimmed.starts_with('*') {
                continue;
            }
            for stmt in trimmed.split(';') {
                let s = stmt.trim();
                if s.is_empty() {
                    continue;
                }
                let cmd = s
                    .split_ascii_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if !override_mode && is_control_analysis_cmd(&cmd) {
                    let promoted = format!(".{s}");
                    let (final_card, info_msg) =
                        normalize_tran_card(&promoted).unwrap_or_else(|| {
                            (
                                promoted.clone(),
                                format!("promoted .control analysis `{s}` to `{promoted}`"),
                            )
                        });
                    saw_analysis_card = true;
                    diagnostics.push(PrepareDiagnostic {
                        severity: "info".to_owned(),
                        line: Some(line_no),
                        message: info_msg,
                    });
                    body_lines.push(final_card);
                } else if cmd == "save" && config.save_signals.is_empty() {
                    let promoted = format!(".{s}");
                    diagnostics.push(PrepareDiagnostic {
                        severity: "info".to_owned(),
                        line: Some(line_no),
                        message: format!("promoted .control save `{s}` to `{promoted}`"),
                    });
                    body_lines.push(promoted);
                } else {
                    diagnostics.push(PrepareDiagnostic {
                        severity: "warning".to_owned(),
                        line: Some(line_no),
                        message: format!("stripped .control command `{s}` in batch mode"),
                    });
                }
            }
            continue;
        }

        if first_word == ".end" {
            continue;
        }

        if is_top_analysis_card(&first_word) {
            if override_mode {
                diagnostics.push(PrepareDiagnostic {
                    severity: "warning".to_owned(),
                    line: Some(line_no),
                    message: format!(
                        "replaced existing `{trimmed}` with Quick-Sim `{:?}` configuration",
                        config.mode
                    ),
                });
                continue;
            }
            saw_analysis_card = true;
            if let Some((expanded, note)) = normalize_tran_card(trimmed) {
                diagnostics.push(PrepareDiagnostic {
                    severity: "info".to_owned(),
                    line: Some(line_no),
                    message: note,
                });
                body_lines.push(expanded);
                continue;
            }
        }

        body_lines.push(raw_line.trim_end().to_owned());
    }

    if in_control {
        diagnostics.push(PrepareDiagnostic {
            severity: "warning".to_owned(),
            line: None,
            message: "unterminated .control block was closed automatically".to_owned(),
        });
    }

    let mut out = String::new();
    let needs_title = body_lines
        .first()
        .is_none_or(|first| first.trim().is_empty() || first.trim_start().starts_with('.'));
    if needs_title {
        out.push_str("* FerroSchem Simulation Deck\n");
    }
    for line in &body_lines {
        out.push_str(line);
        out.push('\n');
    }

    let has_savecurrents = body_lines.iter().any(|l| {
        let t = l.trim();
        !t.starts_with('*') && t.to_ascii_lowercase().contains("savecurrents")
    }) || config
        .extra_options
        .iter()
        .any(|opt| opt.to_ascii_lowercase().contains("savecurrents"))
        || config.custom_directives.as_deref().is_some_and(|c| {
            c.lines().any(|l| {
                let t = l.trim();
                !t.starts_with('*') && t.to_ascii_lowercase().contains("savecurrents")
            })
        });
    if config.save_currents && !has_savecurrents {
        out.push_str(".option savecurrents\n");
    }

    for opt in &config.extra_options {
        let trimmed = opt.trim();
        if trimmed.to_ascii_lowercase().starts_with(".options") {
            let _ = writeln!(out, "{trimmed}");
        } else {
            let _ = writeln!(out, ".options {trimmed}");
        }
    }
    append_solver_options(
        &body_lines,
        !needs_title,
        config,
        &mut out,
        &mut diagnostics,
    );
    if !config.save_signals.is_empty() {
        let _ = write!(out, ".save");
        for sig in &config.save_signals {
            let _ = write!(out, " {}", sig.trim());
        }
        out.push('\n');
    }

    let analysis_summary = match config.mode {
        AnalysisMode::Auto => {
            if !saw_analysis_card {
                out.push_str(".op\n");
                diagnostics.push(PrepareDiagnostic {
                    severity: "info".to_owned(),
                    line: None,
                    message: "no analysis directive found; appended `.op`".to_owned(),
                });
                ".op (default)".to_owned()
            } else {
                "auto-detected".to_owned()
            }
        }
        AnalysisMode::Op => {
            out.push_str(".op\n");
            ".op".to_owned()
        }
        AnalysisMode::Tran => {
            let tran = config.tran.as_ref().ok_or_else(|| {
                SimError::InvalidConfig("tran config required when mode is `tran`".to_owned())
            })?;
            let mut card = format!(".tran {} {}", tran.step.trim(), tran.stop.trim());
            if let Some(start) = &tran.start {
                let _ = write!(card, " {}", start.trim());
            } else if tran.max_step.is_some() {
                card.push_str(" 0");
            }
            if let Some(max_step) = &tran.max_step {
                let _ = write!(card, " {}", max_step.trim());
            }
            if tran.uic {
                card.push_str(" uic");
            }
            let _ = writeln!(out, "{card}");
            card
        }
        AnalysisMode::Ac => {
            let ac = config.ac.as_ref().ok_or_else(|| {
                SimError::InvalidConfig("ac config required when mode is `ac`".to_owned())
            })?;
            let card = format!(
                ".ac {} {} {} {}",
                ac.sweep.as_spice_keyword(),
                ac.points,
                ac.f_start.trim(),
                ac.f_stop.trim()
            );
            let _ = writeln!(out, "{card}");
            card
        }
        AnalysisMode::Dc => {
            let dc = config.dc.as_ref().ok_or_else(|| {
                SimError::InvalidConfig("dc config required when mode is `dc`".to_owned())
            })?;
            let card = format!(
                ".dc {} {} {} {}",
                dc.source.trim(),
                dc.start.trim(),
                dc.stop.trim(),
                dc.step.trim()
            );
            let _ = writeln!(out, "{card}");
            card
        }
        AnalysisMode::Custom => {
            let custom = config.custom_directives.as_deref().unwrap_or("").trim();
            for line in custom.lines() {
                let t = line.trim();
                if !t.is_empty() && !t.eq_ignore_ascii_case(".end") {
                    let _ = writeln!(out, "{t}");
                }
            }
            "custom directives".to_owned()
        }
    };

    let defaults_added = append_builtin_generic_models(
        &body_lines,
        !needs_title,
        config.custom_directives.as_deref(),
        &mut out,
        &mut diagnostics,
    );
    let _ = defaults_added;

    out.push_str(".end\n");
    validate_deck_safety(&out)?;
    diagnostics.extend(validate_deck_behavioral_safety_and_lines(&out)?);

    Ok(PreparedDeck {
        deck: out,
        analysis_summary,
        diagnostics,
    })
}

/// Write the integration method and `trtol`, except those that the netlist sets itself.
fn append_solver_options(
    body_lines: &[String],
    first_is_title: bool,
    config: &AnalysisConfig,
    out: &mut String,
    diagnostics: &mut Vec<PrepareDiagnostic>,
) {
    let mut own = join_spice_continuations(body_lines, first_is_title);
    if let Some(custom) = config.custom_directives.as_deref() {
        let lines: Vec<String> = custom.lines().map(str::to_owned).collect();
        own.extend(join_spice_continuations(&lines, false));
    }
    own.retain(|line| {
        line.split_ascii_whitespace()
            .next()
            .is_some_and(|w| w.to_ascii_lowercase().starts_with(".opt"))
    });
    own.extend(config.extra_options.iter().cloned());
    let sets = |name: &str| {
        own.iter().any(|line| {
            line.to_ascii_lowercase()
                .replace('=', " = ")
                .split_ascii_whitespace()
                .any(|word| word == name)
        })
    };
    for (name, value) in [
        ("method", config.method.map(IntegrationMethod::id)),
        ("trtol", config.trtol.as_deref().map(str::trim)),
    ] {
        let Some(value) = value else { continue };
        if sets(name) {
            diagnostics.push(PrepareDiagnostic {
                severity: "info".to_owned(),
                line: None,
                message: format!(
                    "the schematic sets `{name}` itself, so `{name}={value}` from the settings is not used"
                ),
            });
        } else {
            let _ = writeln!(out, ".options {name}={value}");
        }
    }
}

struct GenericDefaultModel {
    name: &'static str,
    card: &'static str,
}

const GENERIC_DEFAULT_MODELS: &[GenericDefaultModel] = &[
    GenericDefaultModel {
        name: "NMOS",
        card: ".model NMOS NMOS(LEVEL=1 VTO=0.7 KP=200u GAMMA=0.4 PHI=0.6 LAMBDA=0.02 CBD=5f CBS=5f CGSO=2f CGDO=2f)",
    },
    GenericDefaultModel {
        name: "PMOS",
        card: ".model PMOS PMOS(LEVEL=1 VTO=-0.7 KP=100u GAMMA=0.4 PHI=0.6 LAMBDA=0.02 CBD=5f CBS=5f CGSO=2f CGDO=2f)",
    },
    GenericDefaultModel {
        name: "D",
        card: ".model D D(IS=1e-14 RS=1 N=1 CJO=2p)",
    },
    GenericDefaultModel {
        name: "NPN",
        card: ".model NPN NPN(IS=1e-14 BF=100 VAF=100 CJE=2p CJC=1p)",
    },
    GenericDefaultModel {
        name: "PNP",
        card: ".model PNP PNP(IS=1e-14 BF=100 VAF=100 CJE=2p CJC=1p)",
    },
    GenericDefaultModel {
        name: "NJF",
        card: ".model NJF NJF(VTO=-2 BETA=1m LAMBDA=1m)",
    },
    GenericDefaultModel {
        name: "PJF",
        card: ".model PJF PJF(VTO=-2 BETA=1m LAMBDA=1m)",
    },
];

fn append_builtin_generic_models(
    body_lines: &[String],
    first_is_title: bool,
    custom_directives: Option<&str>,
    out: &mut String,
    diagnostics: &mut Vec<PrepareDiagnostic>,
) -> usize {
    let mut defined: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut referenced: [bool; 7] = [false; 7];

    let joined_body = join_spice_continuations(body_lines, first_is_title);
    for line in &joined_body {
        scan_spice_line_for_models(line, &mut defined, &mut referenced);
    }
    if let Some(custom) = custom_directives {
        let custom_lines: Vec<String> = custom.lines().map(str::to_owned).collect();
        for line in join_spice_continuations(&custom_lines, false) {
            scan_spice_line_for_models(&line, &mut defined, &mut referenced);
        }
    }

    let mut missing = Vec::new();
    for (idx, spec) in GENERIC_DEFAULT_MODELS.iter().enumerate() {
        if referenced[idx] && !defined.contains(&spec.name.to_ascii_lowercase()) {
            missing.push(spec);
        }
    }
    if missing.is_empty() {
        return 0;
    }

    out.push_str(
        "* Built-in generic default models (define .model <name> or change model= to override)\n",
    );
    for spec in &missing {
        out.push_str(spec.card);
        out.push('\n');
        diagnostics.push(PrepareDiagnostic {
            severity: "info".to_owned(),
            line: None,
            message: format!(
                "using built-in generic default `.model {}` (define `.model {} ...` or set `model=` to override)",
                spec.name, spec.name
            ),
        });
    }
    missing.len()
}

fn join_spice_continuations(lines: &[String], first_is_title: bool) -> Vec<String> {
    let mut joined: Vec<String> = Vec::new();
    for (idx, raw) in lines.iter().enumerate() {
        if idx == 0 && first_is_title {
            continue;
        }
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }
        if let Some(cont) = trimmed.strip_prefix('+') {
            if let Some(prev) = joined.last_mut() {
                prev.push(' ');
                prev.push_str(cont.trim());
            }
            continue;
        }
        joined.push(trimmed.to_owned());
    }
    joined
}

fn scan_spice_line_for_models(
    line: &str,
    defined: &mut std::collections::BTreeSet<String>,
    referenced: &mut [bool; 7],
) {
    let tokens: Vec<&str> = line.split_ascii_whitespace().collect();
    let Some(&first) = tokens.first() else {
        return;
    };
    let lower_first = first.to_ascii_lowercase();
    if matches!(lower_first.as_str(), ".model" | ".subckt") {
        if let Some(name) = tokens.get(1) {
            defined.insert(name.to_ascii_lowercase());
        }
        return;
    }
    if lower_first.starts_with('.') {
        return;
    }

    let first_byte = lower_first.as_bytes().first().copied().unwrap_or(0);
    match first_byte {
        b'm' => {
            // 4-terminal Mname d g s b model ... (or 3-terminal Mname d g s model k=v ...)
            let model_tok = match tokens.get(5).copied() {
                Some(t) if !t.contains('=') => Some(t),
                _ => tokens.get(4).copied().filter(|t| !t.contains('=')),
            };
            if let Some(tok) = model_tok {
                if tok.eq_ignore_ascii_case("NMOS") {
                    referenced[0] = true;
                } else if tok.eq_ignore_ascii_case("PMOS") {
                    referenced[1] = true;
                }
            }
        }
        b'd' => {
            if let Some(&tok) = tokens.get(3)
                && tok.eq_ignore_ascii_case("D")
            {
                referenced[2] = true;
            }
        }
        b'q' => {
            for idx in [4usize, 5usize] {
                if let Some(&tok) = tokens.get(idx)
                    && !tok.contains('=')
                {
                    if tok.eq_ignore_ascii_case("NPN") {
                        referenced[3] = true;
                    } else if tok.eq_ignore_ascii_case("PNP") {
                        referenced[4] = true;
                    }
                }
            }
        }
        b'j' => {
            if let Some(&tok) = tokens.get(4)
                && !tok.contains('=')
            {
                if tok.eq_ignore_ascii_case("NJF") {
                    referenced[5] = true;
                } else if tok.eq_ignore_ascii_case("PJF") {
                    referenced[6] = true;
                }
            }
        }
        _ => {}
    }
}

/// Safely expand PDK model path variables (e.g. `$PDK_ROOT`, `${PDK_ROOT}`,
/// `$::SKYWATER_MODELS`) inside `.lib` / `.include` lines strictly outside `.control` blocks.
///
/// Values containing newlines or control characters are rejected with a diagnostic so
/// environment values can never inject extra SPICE or `.control` commands.
///
/// `other_roots` gives the folder of a PDK, by name, that is not in `$PDK_ROOT`:
/// `$PDK_ROOT/<name>/...` then means that folder.
#[must_use]
pub fn expand_pdk_model_vars(
    deck: &str,
    vars: &BTreeMap<String, String>,
    other_roots: &BTreeMap<String, String>,
) -> (String, Vec<String>) {
    let mut out = String::with_capacity(deck.len());
    let mut diagnostics = Vec::new();
    let mut in_control = false;

    for line in deck.split_inclusive('\n') {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with(".control") {
            in_control = true;
            out.push_str(line);
            continue;
        }
        if lower.starts_with(".endc") {
            in_control = false;
            out.push_str(line);
            continue;
        }
        if in_control
            || !(lower.starts_with(".lib ")
                || lower.starts_with(".lib\t")
                || lower.starts_with(".include ")
                || lower.starts_with(".include\t")
                || lower.starts_with(".inc ")
                || lower.starts_with(".inc\t"))
        {
            out.push_str(line);
            continue;
        }

        let (rewritten, line_diags) = expand_vars_in_include_line(line, vars, other_roots);
        diagnostics.extend(line_diags);
        out.push_str(&rewritten);
    }

    (out, diagnostics)
}

fn expand_vars_in_include_line(
    line: &str,
    vars: &BTreeMap<String, String>,
    other_roots: &BTreeMap<String, String>,
) -> (String, Vec<String>) {
    let mut out = String::with_capacity(line.len());
    let mut diags = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] != b'$' {
            let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&line[i..i + ch_len]);
            i += ch_len;
            continue;
        }

        let rest = &line[i + 1..];
        let (var_name, consumed) = if let Some(after_brace) = rest.strip_prefix('{') {
            if let Some(close) = after_brace.find('}') {
                let name = &after_brace[..close];
                if is_valid_var_name(name) {
                    (Some(name), 1 + close + 1 + 1)
                } else {
                    (None, 1)
                }
            } else {
                (None, 1)
            }
        } else {
            let (after_ns, ns_len) = if let Some(s) = rest.strip_prefix("::") {
                (s, 2)
            } else {
                (rest, 0)
            };
            let name_len = after_ns
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
            if name_len > 0 {
                (Some(&after_ns[..name_len]), 1 + ns_len + name_len)
            } else {
                (None, 1)
            }
        };

        let Some(name) = var_name else {
            out.push('$');
            i += 1;
            continue;
        };

        let other_root = (name == "PDK_ROOT")
            .then(|| line[i + consumed..].strip_prefix('/')?.split('/').next())
            .flatten()
            .and_then(|pdk| other_roots.get(pdk));
        if let Some(val) = other_root.or_else(|| vars.get(name)) {
            if val.chars().any(char::is_control) {
                diags.push(format!(
                    "rejected unsafe control character in PDK variable `{name}`"
                ));
                out.push_str(&line[i..i + consumed]);
            } else {
                out.push_str(val);
            }
        } else {
            if matches!(
                name,
                "PDK_ROOT" | "SKYWATER_MODELS" | "GF180MCU_MODELS" | "IHP_MODELS"
            ) {
                diags.push(format!(
                    "unresolved PDK model variable `${name}` in `.lib`/`.include`"
                ));
            }
            out.push_str(&line[i..i + consumed]);
        }
        i += consumed;
    }

    (out, diags)
}

fn is_valid_var_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn is_control_analysis_cmd(cmd: &str) -> bool {
    matches!(cmd, "op" | "dc" | "ac" | "tran" | "tf" | "noise")
}

fn is_top_analysis_card(first_word: &str) -> bool {
    matches!(
        first_word,
        ".op" | ".dc" | ".ac" | ".tran" | ".tf" | ".noise"
    )
}

/// Format a positive physical value in clean SPICE engineering notation (e.g. `1m`, `100u`, `1n`).
#[must_use]
pub fn format_spice_eng(value: f64) -> String {
    if !value.is_finite() || value <= 0.0 {
        return "1u".to_owned();
    }
    const SCALES: &[(f64, &str)] = &[
        (1e9, "G"),
        (1e6, "Meg"),
        (1e3, "k"),
        (1.0, ""),
        (1e-3, "m"),
        (1e-6, "u"),
        (1e-9, "n"),
        (1e-12, "p"),
        (1e-15, "f"),
    ];
    for &(scale, suffix) in SCALES {
        if value >= scale * (1.0 - 1e-9) {
            let scaled = value / scale;
            let rounded = format!("{scaled:.3}");
            let trimmed = rounded.trim_end_matches('0').trim_end_matches('.');
            return format!("{trimmed}{suffix}");
        }
    }
    format!("{value:.3e}")
}

/// Expand single-argument `.tran <tstop> [uic]` to `.tran <tstop/1000> <tstop> [uic]`.
pub(crate) fn normalize_tran_card(trimmed: &str) -> Option<(String, String)> {
    let mut parts = trimmed.split_ascii_whitespace();
    let head = parts.next()?;
    if !head.eq_ignore_ascii_case(".tran") {
        return None;
    }
    let mut has_uic = false;
    let mut num_args: Vec<&str> = Vec::new();
    for tok in parts {
        if tok.eq_ignore_ascii_case("uic") {
            has_uic = true;
        } else {
            num_args.push(tok);
        }
    }
    if num_args.len() != 1 {
        return None;
    }
    let tstop_tok = num_args[0];
    let tstop = crate::extmodel::testbench::parse_spice_number(tstop_tok)?;
    if !tstop.is_finite() || tstop <= 0.0 {
        return None;
    }
    let tstep_tok = format_spice_eng(tstop / 1000.0);
    let expanded = if has_uic {
        format!(".tran {tstep_tok} {tstop_tok} uic")
    } else {
        format!(".tran {tstep_tok} {tstop_tok}")
    };
    let note = format!("expanded single-argument `{trimmed}` to `{expanded}`");
    Some((expanded, note))
}

fn validate_single_line_token(label: &str, value: &str) -> Result<(), SimError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(SimError::InvalidConfig(format!("{label} cannot be empty")));
    }
    if trimmed.chars().any(|c| c == '\n' || c == '\r' || c == '\0') {
        return Err(SimError::InvalidConfig(format!(
            "{label} cannot contain newlines or NUL bytes"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
