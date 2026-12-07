// SPDX-License-Identifier: GPL-3.0-or-later
//! Multi-corner SPICE sweep specifications (`.temp`, `.lib` section, `.param`)
//! and safe deck rewriting (`wasm32`-clean).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::SimError;
use crate::backend::MAX_DECK_BYTES;
use crate::config::validate_deck_safety;

/// Maximum number of corners allowed in a single sweep configuration.
pub const MAX_CORNERS: usize = 32;

const fn default_true() -> bool {
    true
}

/// Process / Voltage / Temperature (PVT) corner override applied to a prepared SPICE deck.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CornerSpec {
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub temp_c: Option<f64>,
    #[serde(default)]
    pub lib_section: Option<String>,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    #[serde(default)]
    pub extra_directives: Vec<String>,
}

impl CornerSpec {
    /// Construct an enabled corner with the given `name`.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            enabled: true,
            temp_c: None,
            lib_section: None,
            params: BTreeMap::new(),
            extra_directives: Vec::new(),
        }
    }
}

/// Standard 3-corner PVT preset (`tt` @ 27°C, `ff` @ -40°C, `ss` @ 125°C).
#[must_use]
pub fn default_pvt_corners() -> Vec<CornerSpec> {
    vec![
        CornerSpec {
            name: "tt".to_owned(),
            enabled: true,
            temp_c: Some(27.0),
            lib_section: Some("tt".to_owned()),
            params: BTreeMap::new(),
            extra_directives: Vec::new(),
        },
        CornerSpec {
            name: "ff".to_owned(),
            enabled: true,
            temp_c: Some(-40.0),
            lib_section: Some("ff".to_owned()),
            params: BTreeMap::new(),
            extra_directives: Vec::new(),
        },
        CornerSpec {
            name: "ss".to_owned(),
            enabled: true,
            temp_c: Some(125.0),
            lib_section: Some("ss".to_owned()),
            params: BTreeMap::new(),
            extra_directives: Vec::new(),
        },
    ]
}

fn is_safe_spice_token(raw: &str) -> bool {
    let trimmed = raw.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 64
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'+'))
}

fn is_safe_param_value(raw: &str) -> bool {
    let trimmed = raw.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 128
        && !trimmed.contains(['\n', '\r', ';', '`'])
        && !trimmed.to_ascii_lowercase().contains("shell")
}

/// Validate a slice of [`CornerSpec`] definitions against bounds and deck injection guards.
pub fn validate_corners(corners: &[CornerSpec]) -> Result<(), SimError> {
    if corners.len() > MAX_CORNERS {
        return Err(SimError::LimitExceeded("corner count exceeds MAX_CORNERS"));
    }
    for corner in corners {
        if corner.name.trim().is_empty() {
            return Err(SimError::InvalidConfig(
                "corner `name` must be non-empty".to_owned(),
            ));
        }
        if corner.name.contains(['\n', '\r']) {
            return Err(SimError::InvalidConfig(
                "corner `name` cannot contain newlines".to_owned(),
            ));
        }
        if let Some(temp) = corner.temp_c
            && (!temp.is_finite() || !(-273.15..=1000.0).contains(&temp))
        {
            return Err(SimError::InvalidConfig(format!(
                "corner `{}` temperature {temp} out of range (-273.15..=1000.0)",
                corner.name
            )));
        }
        if let Some(sec) = corner.lib_section.as_deref()
            && !sec.trim().is_empty()
            && !is_safe_spice_token(sec)
        {
            return Err(SimError::InvalidConfig(format!(
                "corner `{}` has unsafe lib_section `{sec}`",
                corner.name
            )));
        }
        for (k, v) in &corner.params {
            if !is_safe_spice_token(k) {
                return Err(SimError::InvalidConfig(format!(
                    "corner `{}` has invalid parameter name `{k}`",
                    corner.name
                )));
            }
            if !is_safe_param_value(v) {
                return Err(SimError::InvalidConfig(format!(
                    "corner `{}` has invalid parameter value for `{k}`",
                    corner.name
                )));
            }
        }
        for dir in &corner.extra_directives {
            validate_deck_safety(dir)?;
        }
    }
    Ok(())
}

fn rewrite_lib_section(line: &str, new_section: &str) -> Option<String> {
    let trimmed = line.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with(".lib") {
        return None;
    }
    let after_kw = trimmed.get(4..)?;
    if !after_kw.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = after_kw.trim();
    if let Some(last_quote) = rest.rfind('"') {
        let after_quote = rest.get(last_quote + 1..)?;
        if after_quote.trim().is_empty() {
            return None;
        }
        let prefix = rest.get(..=last_quote)?;
        return Some(format!(".lib {prefix} {new_section}"));
    }
    let (path_part, last_tok) = rest.rsplit_once(char::is_whitespace)?;
    if path_part.trim().is_empty() || last_tok.trim().is_empty() {
        return None;
    }
    Some(format!(".lib {} {new_section}", path_part.trim_end()))
}

fn format_corner_cards(corner: &CornerSpec) -> Vec<String> {
    let mut cards = Vec::new();
    if let Some(temp) = corner.temp_c {
        cards.push(format!(".temp {temp}"));
    }
    if !corner.params.is_empty() {
        let mut line = String::from(".param");
        for (k, v) in &corner.params {
            let _ = write!(line, " {}={}", k.trim(), v.trim());
        }
        cards.push(line);
    }
    for dir in &corner.extra_directives {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            cards.push(trimmed.to_owned());
        }
    }
    cards
}

/// Apply `corner` overrides (`.lib` section, `.temp`, `.param`, `extra_directives`)
/// cleanly onto `base_deck` and validate safety.
pub fn apply_corner_to_deck(base_deck: &str, corner: &CornerSpec) -> Result<String, SimError> {
    validate_deck_safety(base_deck)?;
    validate_corners(std::slice::from_ref(corner))?;

    let lib_section = corner
        .lib_section
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let corner_cards = format_corner_cards(corner);
    let mut inserted_cards = corner_cards.is_empty();

    let mut out_lines: Vec<String> = Vec::new();
    for line in base_deck.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();

        if corner.temp_c.is_some()
            && (lower == ".temp" || lower.starts_with(".temp ") || lower.starts_with(".temp\t"))
        {
            continue;
        }

        if !inserted_cards && (lower.starts_with(".control") || lower == ".end") {
            out_lines.extend(corner_cards.iter().cloned());
            inserted_cards = true;
        }

        if let Some(sec) = lib_section
            && let Some(rewritten) = rewrite_lib_section(line, sec)
        {
            out_lines.push(rewritten);
            continue;
        }

        out_lines.push(line.to_owned());
    }

    if !inserted_cards {
        out_lines.extend(corner_cards);
    }

    let mut result = out_lines.join("\n");
    if base_deck.ends_with('\n') && !result.ends_with('\n') {
        result.push('\n');
    }
    if result.len() > MAX_DECK_BYTES {
        return Err(SimError::LimitExceeded(
            "corner deck exceeds MAX_DECK_BYTES",
        ));
    }
    validate_deck_safety(&result)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_pvt_corners_provides_tt_ff_ss_preset_and_validates()
    -> Result<(), Box<dyn std::error::Error>> {
        let pvt = default_pvt_corners();
        assert_eq!(pvt.len(), 3);
        assert_eq!(pvt[0].name, "tt");
        assert_eq!(pvt[0].temp_c, Some(27.0));
        assert_eq!(pvt[0].lib_section.as_deref(), Some("tt"));
        assert!(pvt[0].enabled);

        assert_eq!(pvt[1].name, "ff");
        assert_eq!(pvt[1].temp_c, Some(-40.0));
        assert_eq!(pvt[1].lib_section.as_deref(), Some("ff"));
        assert!(pvt[1].enabled);

        assert_eq!(pvt[2].name, "ss");
        assert_eq!(pvt[2].temp_c, Some(125.0));
        assert_eq!(pvt[2].lib_section.as_deref(), Some("ss"));
        assert!(pvt[2].enabled);

        validate_corners(&pvt)?;
        Ok(())
    }

    #[test]
    fn apply_corner_to_deck_rewrites_lib_temp_param_and_extra_directives()
    -> Result<(), Box<dyn std::error::Error>> {
        let base_deck = "\
* Corner Sweep Deck
.lib \"/pdk/sky/libs.tech/ngspice/sky.lib.spice\" tt
.lib /pdk/other/corner_models.lib nom
.TEMP 25
V1 vdd 0 DC 1.8
R1 vdd out 1k
.tran 1n 50n
.end
";
        let mut ff = CornerSpec::new("ff");
        ff.temp_c = Some(-40.0);
        ff.lib_section = Some("ff".to_owned());
        ff.params.insert("vdd_val".to_owned(), "1.98".to_owned());
        ff.params.insert("r_scale".to_owned(), "0.85".to_owned());
        ff.extra_directives
            .push(".option abstol=1e-12 reltol=1e-4".to_owned());

        let rewritten = apply_corner_to_deck(base_deck, &ff)?;
        assert!(
            rewritten.contains(".lib \"/pdk/sky/libs.tech/ngspice/sky.lib.spice\" ff"),
            "expected quoted .lib rewritten, got:\n{rewritten}"
        );
        assert!(
            rewritten.contains(".lib /pdk/other/corner_models.lib ff"),
            "expected unquoted .lib rewritten, got:\n{rewritten}"
        );
        assert!(!rewritten.contains(".TEMP 25"));
        assert!(rewritten.contains(".temp -40"));
        assert!(rewritten.contains(".param r_scale=0.85 vdd_val=1.98"));
        assert!(rewritten.contains(".option abstol=1e-12 reltol=1e-4"));

        // Cards must appear before `.end`.
        let temp_pos = rewritten.find(".temp -40").ok_or("missing .temp")?;
        let end_pos = rewritten.find(".end").ok_or("missing .end")?;
        assert!(temp_pos < end_pos);

        // Also verifies injection before `.control` when `.temp` was absent.
        let ctrl_deck = "* Ctrl\nV1 a 0 1\n.control\nop\n.endc\n.end\n";
        let mut ss = CornerSpec::new("ss");
        ss.temp_c = Some(125.0);
        let rewritten_ctrl = apply_corner_to_deck(ctrl_deck, &ss)?;
        let ss_temp = rewritten_ctrl
            .find(".temp 125")
            .ok_or("missing .temp 125")?;
        let ctrl_pos = rewritten_ctrl.find(".control").ok_or("missing .control")?;
        assert!(ss_temp < ctrl_pos);
        Ok(())
    }

    #[test]
    fn validate_corners_and_apply_reject_unsafe_directives_and_invalid_fields() {
        // Unsafe `.control` / `shell` in extra_directives
        let mut unsafe_shell = CornerSpec::new("bad_shell");
        unsafe_shell
            .extra_directives
            .push(".control\nshell whoami\n.endc".to_owned());
        assert!(matches!(
            validate_corners(&[unsafe_shell.clone()]),
            Err(SimError::UnsafeDeck(_))
        ));
        assert!(matches!(
            apply_corner_to_deck("* ok\n.op\n.end\n", &unsafe_shell),
            Err(SimError::UnsafeDeck(_))
        ));

        // Backtick command injection inside `.control`
        let mut unsafe_backtick = CornerSpec::new("bad_tick");
        unsafe_backtick
            .extra_directives
            .push(".control\necho `id`\n.endc".to_owned());
        assert!(matches!(
            validate_corners(&[unsafe_backtick]),
            Err(SimError::UnsafeDeck(_))
        ));

        // Bang shell escape inside `.control`
        let mut unsafe_bang = CornerSpec::new("bad_bang");
        unsafe_bang
            .extra_directives
            .push(".control\n!rm -rf /tmp/x\n.endc".to_owned());
        assert!(matches!(
            validate_corners(&[unsafe_bang]),
            Err(SimError::UnsafeDeck(_))
        ));

        // Unsafe lib_section or parameter value
        let mut bad_sec = CornerSpec::new("bad_sec");
        bad_sec.lib_section = Some("tt;shell id".to_owned());
        assert!(matches!(
            validate_corners(&[bad_sec]),
            Err(SimError::InvalidConfig(_))
        ));

        let mut bad_param = CornerSpec::new("bad_param");
        bad_param
            .params
            .insert("vdd".to_owned(), "1.8`id`".to_owned());
        assert!(matches!(
            validate_corners(&[bad_param]),
            Err(SimError::InvalidConfig(_))
        ));

        // Out-of-range temperature
        let mut bad_temp = CornerSpec::new("bad_temp");
        bad_temp.temp_c = Some(-300.0);
        assert!(matches!(
            validate_corners(&[bad_temp]),
            Err(SimError::InvalidConfig(_))
        ));

        // Empty corner name
        let empty_name = CornerSpec::new("   ");
        assert!(matches!(
            validate_corners(&[empty_name]),
            Err(SimError::InvalidConfig(_))
        ));

        // Too many corners (> MAX_CORNERS)
        let too_many: Vec<CornerSpec> = (0..=MAX_CORNERS)
            .map(|i| CornerSpec::new(format!("c{i}")))
            .collect();
        assert!(matches!(
            validate_corners(&too_many),
            Err(SimError::LimitExceeded(_))
        ));
    }
}
