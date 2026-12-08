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
                    saw_analysis_card = true;
                    diagnostics.push(PrepareDiagnostic {
                        severity: "info".to_owned(),
                        line: Some(line_no),
                        message: format!("promoted .control analysis `{s}` to `{promoted}`"),
                    });
                    body_lines.push(promoted);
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

    out.push_str(".end\n");
    validate_deck_safety(&out)?;
    diagnostics.extend(validate_deck_behavioral_safety_and_lines(&out)?);

    Ok(PreparedDeck {
        deck: out,
        analysis_summary,
        diagnostics,
    })
}

/// Safely expand PDK model path variables (e.g. `$PDK_ROOT`, `${PDK_ROOT}`,
/// `$::SKYWATER_MODELS`) inside `.lib` / `.include` lines strictly outside `.control` blocks.
///
/// Values containing newlines or control characters are rejected with a diagnostic so
/// environment values can never inject extra SPICE or `.control` commands.
#[must_use]
pub fn expand_pdk_model_vars(deck: &str, vars: &BTreeMap<String, String>) -> (String, Vec<String>) {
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

        let (rewritten, line_diags) = expand_vars_in_include_line(line, vars);
        diagnostics.extend(line_diags);
        out.push_str(&rewritten);
    }

    (out, diagnostics)
}

fn expand_vars_in_include_line(
    line: &str,
    vars: &BTreeMap<String, String>,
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

        if let Some(val) = vars.get(name) {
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
mod tests {
    use super::*;

    #[test]
    fn auto_mode_promotes_xschem_control_analysis_and_strips_interactive_plot()
    -> Result<(), SimError> {
        let netlist = "\
** sch_path: rc.sch
V1 in 0 AC 1
R1 in out 1k
C1 out 0 1n
.model dmod D
.param rval=1k
.control
save all
ac dec 10 1k 1Meg
plot vdb(out)
write rc.raw
quit
.endc
.end
";
        let prepared = prepare_deck(netlist, &AnalysisConfig::default())?;
        assert!(prepared.deck.contains(".model dmod D"));
        assert!(prepared.deck.contains(".param rval=1k"));
        assert!(prepared.deck.contains(".save all"));
        assert!(prepared.deck.contains(".ac dec 10 1k 1Meg"));
        assert!(!prepared.deck.contains(".control"));
        assert!(!prepared.deck.contains("plot vdb(out)"));
        assert!(!prepared.deck.contains("write rc.raw"));
        assert!(prepared.deck.ends_with(".end\n"));
        assert!(!prepared.diagnostics.is_empty());
        Ok(())
    }

    #[test]
    fn quick_sim_modes_replace_existing_analysis_and_preserve_models() -> Result<(), SimError> {
        let netlist = "\
* Amplifier
.lib /pdk/models.lib tt
V1 in 0 1
.op
.tran 1n 100n
.end
";
        let cfg = AnalysisConfig {
            mode: AnalysisMode::Ac,
            ac: Some(AcConfig {
                sweep: AcSweepKind::Dec,
                points: 20,
                f_start: "10".to_owned(),
                f_stop: "10Meg".to_owned(),
            }),
            save_signals: vec!["v(out)".to_owned()],
            extra_options: vec!["temp=27".to_owned()],
            ..AnalysisConfig::default()
        };
        let prepared = prepare_deck(netlist, &cfg)?;
        assert!(prepared.deck.contains(".lib /pdk/models.lib tt"));
        assert!(prepared.deck.contains(".options temp=27"));
        assert!(prepared.deck.contains(".save v(out)"));
        assert!(prepared.deck.contains(".ac dec 20 10 10Meg"));
        assert!(!prepared.deck.contains("\n.op\n"));
        assert!(!prepared.deck.contains("\n.tran"));
        Ok(())
    }

    #[test]
    fn quick_sim_override_preserves_control_save_unless_save_signals_overridden()
    -> Result<(), SimError> {
        let netlist = "\
* Bandgap TB
V1 in 0 1.8
R1 in out 1k
.control
save v(out)
save all
tran 10n 1u
.endc
.end
";
        let tran_cfg = AnalysisConfig {
            mode: AnalysisMode::Tran,
            tran: Some(TranConfig {
                step: "1n".to_owned(),
                stop: "100n".to_owned(),
                start: None,
                max_step: None,
                uic: false,
            }),
            ..AnalysisConfig::default()
        };
        let preserved = prepare_deck(netlist, &tran_cfg)?;
        assert!(preserved.deck.contains(".save v(out)"));
        assert!(preserved.deck.contains(".save all"));
        assert!(preserved.deck.contains(".tran 1n 100n"));

        let mut override_save = tran_cfg;
        override_save.save_signals = vec!["v(in)".to_owned()];
        let stripped = prepare_deck(netlist, &override_save)?;
        assert!(!stripped.deck.contains(".save v(out)"));
        assert!(stripped.deck.contains(".save v(in)"));
        Ok(())
    }

    #[test]
    fn rejects_unsafe_control_shell_and_newline_injection() {
        let shell_deck = "* bad\n.control\nshell rm -rf /\n.endc\n.end\n";
        assert!(matches!(
            validate_deck_safety(shell_deck),
            Err(SimError::UnsafeDeck(_))
        ));
        assert!(matches!(
            prepare_deck(shell_deck, &AnalysisConfig::default()),
            Err(SimError::UnsafeDeck(_))
        ));

        let bang_deck = "* bad\n.control\nop; !whoami\n.endc\n";
        assert!(matches!(
            validate_deck_safety(bang_deck),
            Err(SimError::UnsafeDeck(_))
        ));

        let injected = AnalysisConfig {
            mode: AnalysisMode::Tran,
            tran: Some(TranConfig {
                step: "1n".to_owned(),
                stop: "1u\n.control\nshell id\n.endc".to_owned(),
                start: None,
                max_step: None,
                uic: false,
            }),
            ..AnalysisConfig::default()
        };
        assert!(matches!(
            prepare_deck("* ok\nV1 1 0 1\n", &injected),
            Err(SimError::InvalidConfig(_))
        ));
    }

    #[test]
    fn expands_pdk_vars_only_in_include_lines_outside_control_blocks() {
        let mut vars = BTreeMap::new();
        vars.insert("PDK_ROOT".to_owned(), "/opt/pdk".to_owned());
        vars.insert(
            "SKYWATER_MODELS".to_owned(),
            "/opt/pdk/sky130A/libs.tech/ngspice".to_owned(),
        );
        vars.insert("EVIL".to_owned(), "/tmp/ok\nshell id".to_owned());

        let deck = "\
* PDK test
.lib $::SKYWATER_MODELS/sky130.lib.spice tt
.include ${PDK_ROOT}/extra.inc
.include $EVIL/bad.inc
.control
echo $PDK_ROOT
.endc
.end
";
        let (expanded, diags) = expand_pdk_model_vars(deck, &vars);
        assert!(expanded.contains(".lib /opt/pdk/sky130A/libs.tech/ngspice/sky130.lib.spice tt"));
        assert!(expanded.contains(".include /opt/pdk/extra.inc"));
        assert!(expanded.contains(".include $EVIL/bad.inc"));
        assert!(expanded.contains("echo $PDK_ROOT"));
        assert!(diags.iter().any(|d| d.contains("EVIL")));
    }

    #[test]
    fn savecurrents_option_defaults_on_avoids_duplication_and_can_disable() -> Result<(), SimError>
    {
        let netlist = "* Divider\nV1 in 0 5\nR1 in out 1k\n.end\n";
        let default_cfg = AnalysisConfig::default();
        assert!(default_cfg.save_currents);
        let prepared_on = prepare_deck(netlist, &default_cfg)?;
        assert!(prepared_on.deck.contains(".option savecurrents\n"));

        let disabled_cfg = AnalysisConfig {
            save_currents: false,
            ..AnalysisConfig::default()
        };
        let prepared_off = prepare_deck(netlist, &disabled_cfg)?;
        assert!(!prepared_off.deck.contains("savecurrents"));

        let already = "* Divider\nV1 in 0 5\n.option savecurrents\nR1 in out 1k\n.end\n";
        let prepared_dup = prepare_deck(already, &default_cfg)?;
        assert_eq!(prepared_dup.deck.matches("savecurrents").count(), 1);
        Ok(())
    }

    #[test]
    fn prepare_deck_reports_malformed_bsource_equations_as_diagnostics() -> Result<(), SimError> {
        let bad = "* Behavioral test\nB1 out 0 V = (V(in) + 1\n.op\n.end\n";
        let prepared = prepare_deck(bad, &AnalysisConfig::default())?;
        assert!(
            prepared
                .diagnostics
                .iter()
                .any(|d| d.severity == "error" && d.message.contains("unclosed `(`"))
        );

        let unsafe_bsource = "* Behavioral test\nB1 out 0 V = `id`\n.op\n.end\n";
        assert!(matches!(
            prepare_deck(unsafe_bsource, &AnalysisConfig::default()),
            Err(SimError::UnsafeDeck(_))
        ));
        Ok(())
    }

    #[test]
    fn rejects_unbounded_control_loops_and_bridge_control_loops() {
        for bad in [
            ".control\nwhile true\nop\nend\n.endc\n",
            ".control\ndowhile 1\nop\nend\n.endc\n",
            ".control\nrepeat\nop\nend\n.endc\n",
            ".control\ngoto loop\n.endc\n",
        ] {
            assert!(
                matches!(validate_deck_safety(bad), Err(SimError::UnsafeDeck(_))),
                "expected UnsafeDeck for {bad}"
            );
            assert!(matches!(
                validate_bridge_control_safety(bad),
                Err(SimError::UnsafeDeck(_))
            ));
        }

        let bounded = ".control\nlet run = 0\ndowhile run <= 10\nlet run = run + 1\nend\n.endc\n";
        assert!(validate_deck_safety(bounded).is_ok());
        assert!(matches!(
            validate_bridge_control_safety(bounded),
            Err(SimError::UnsafeDeck(_))
        ));
    }
}
