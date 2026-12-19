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
    // Imported board models keep their own `.lib` sections: a PDK corner never
    // switches them.
    let mut in_board_model = false;
    for line in base_deck.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if trimmed.eq_ignore_ascii_case(crate::extmodel::pdk_mix::BOARD_MODEL_BEGIN) {
            in_board_model = true;
        } else if trimmed.eq_ignore_ascii_case(crate::extmodel::pdk_mix::BOARD_MODEL_END) {
            in_board_model = false;
        }
        if in_board_model {
            out_lines.push(line.to_owned());
            continue;
        }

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

/// The deck of each corner in `corners`, in order. Two corners that give the same deck would
/// run the same simulation under different names, as when a corner is named `ff` but has no
/// model section, so its results would be the typical models labelled `ff`; that is refused.
pub fn corner_decks(base_deck: &str, corners: &[CornerSpec]) -> Result<Vec<String>, SimError> {
    let mut decks: Vec<String> = Vec::with_capacity(corners.len());
    for corner in corners {
        let deck = apply_corner_to_deck(base_deck, corner)?;
        if let Some(same) = decks.iter().position(|d| *d == deck) {
            let first = corners.get(same).map_or("", |c| c.name.as_str());
            return Err(SimError::InvalidConfig(format!(
                "corners `{first}` and `{}` would run the same netlist: give each a model \
                 section (lib_section, `--corner {}::{}` on the command line) or a \
                 temperature, parameter or directive of its own",
                corner.name, corner.name, corner.name
            )));
        }
        decks.push(deck);
    }
    Ok(decks)
}
