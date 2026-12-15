// SPDX-License-Identifier: GPL-3.0-or-later
//! How much a model can read and write: its context window and its longest
//! answer, both in tokens.
//!
//! Limits come from four places, best first: what the user set in
//! Preferences > AI, what the provider said about the model, the typical
//! value for the model's family (`data/model-limits.toml`), and a plain
//! default for the kind of provider.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// The data file with typical limits for common model families.
const MODEL_LIMITS_TOML: &str = include_str!("../data/model-limits.toml");

/// Largest token count believed from any source; larger ones are dropped as nonsense.
pub const MAX_LIMIT_TOKENS: u32 = 10_000_000;

/// Limits used for a model on this computer when nothing better is known.
pub const DEFAULT_LOCAL_LIMITS: ModelLimits = ModelLimits {
    context_window: Some(8192),
    max_output: Some(2048),
};

/// Limits used for a model reached online when nothing better is known.
pub const DEFAULT_ONLINE_LIMITS: ModelLimits = ModelLimits {
    context_window: Some(128_000),
    max_output: Some(4096),
};

/// A model's context window and longest answer, in tokens. `None` is unknown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelLimits {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_output: Option<u32>,
}

impl ModelLimits {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.context_window.is_none() && self.max_output.is_none()
    }

    /// Each limit from `self`, or from `other` where `self` has none.
    #[must_use]
    pub const fn or(self, other: Self) -> Self {
        Self {
            context_window: match self.context_window {
                Some(v) => Some(v),
                None => other.context_window,
            },
            max_output: match self.max_output {
                Some(v) => Some(v),
                None => other.max_output,
            },
        }
    }

    /// Drop values that cannot be real (zero or absurdly large).
    #[must_use]
    pub fn sane(self) -> Self {
        let ok = |v: Option<u32>| v.filter(|n| (1..=MAX_LIMIT_TOKENS).contains(n));
        Self {
            context_window: ok(self.context_window),
            max_output: ok(self.max_output),
        }
    }
}

/// Where one shown limit came from, so Preferences can say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitSource {
    /// The user set it.
    User,
    /// The provider reported it for this model.
    Provider,
    /// Typical for the model's family.
    Typical,
    /// Nothing was known; a plain default.
    Default,
}

impl LimitSource {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::User => "set by you",
            Self::Provider => "from the provider",
            Self::Typical => "typical for this model",
            Self::Default => "default",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FamilyFile {
    #[serde(default)]
    family: Vec<Family>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Family {
    #[serde(rename = "match")]
    patterns: Vec<String>,
    #[serde(default)]
    context: Option<u32>,
    #[serde(default)]
    output: Option<u32>,
}

fn families() -> &'static [Family] {
    static FAMILIES: OnceLock<Vec<Family>> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        toml::from_str::<FamilyFile>(MODEL_LIMITS_TOML)
            .map(|f| f.family)
            .unwrap_or_default()
    })
}

/// Typical limits for `model`'s family, if the data file knows it.
#[must_use]
pub fn typical_limits(model: &str) -> Option<ModelLimits> {
    let name: String = model
        .to_lowercase()
        .chars()
        .map(|c| if matches!(c, '_' | ':' | ' ') { '-' } else { c })
        .collect();
    families()
        .iter()
        .find(|f| f.patterns.iter().any(|p| name.contains(p.as_str())))
        .map(|f| {
            ModelLimits {
                context_window: f.context,
                max_output: f.output,
            }
            .sane()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_file_parses_and_specific_families_win() {
        assert!(!families().is_empty());
        let long = typical_limits("mlx-community/Llama-3.1-8B-Instruct-4bit");
        assert_eq!(long.and_then(|l| l.context_window), Some(131_072));
        let short = typical_limits("llama3:8b");
        assert_eq!(short.and_then(|l| l.context_window), Some(8192));
        assert_eq!(
            typical_limits("qwen3-coder:30b").and_then(|l| l.max_output),
            Some(65_536)
        );
        assert_eq!(typical_limits("my-own-model"), None);
    }
}
