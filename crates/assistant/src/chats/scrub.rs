// SPDX-License-Identifier: GPL-3.0-or-later
//! The last guard before a saved chat reaches the disk or browser storage.
//!
//! A chat never holds a key on purpose: keys live in the keychain and the
//! request headers are never saved. But a user may paste a key into a prompt,
//! or a tool result may echo one, so every string of a saved chat goes through
//! [`scrub_text`] on its way out. It replaces what looks like a credential:
//! the token after `Bearer`, keys with an `sk-`-style prefix, and long
//! key-like runs after words such as `key`, `token` or `secret`. The hosts also
//! pass the values the session actually holds ([`Scrubber::with_known`]), which
//! are removed wherever they appear.

use std::borrow::Cow;
use std::sync::OnceLock;

use regex_lite::Regex;
use serde_json::Value;

/// What a removed secret is replaced with.
pub const REDACTED: &str = "[redacted]";

/// Shortest exact secret value removed by [`Scrubber::with_known`]; shorter
/// ones would also remove ordinary words.
const MIN_KNOWN_SECRET_CHARS: usize = 8;

struct Patterns {
    bearer: Regex,
    prefixed: Regex,
    labelled: Regex,
}

fn patterns() -> Option<&'static Patterns> {
    static PATTERNS: OnceLock<Option<Patterns>> = OnceLock::new();
    PATTERNS
        .get_or_init(|| {
            Some(Patterns {
                bearer: Regex::new(r"(?i)\b(bearer)(\s+)([A-Za-z0-9._~+/=-]{12,})").ok()?,
                // `sk-...`, `sk-proj-...`, `pk_live_...` and the like.
                prefixed: Regex::new(r"\b(?:sk|pk|rk)[-_][A-Za-z0-9_-]{16,}").ok()?,
                // `api_key: ...`, `"token": "..."`, `secret=...`, `password ...`.
                labelled: Regex::new(
                    r#"(?i)((?:api[_-]?key|access[_-]?key|key|token|secret|password|passwd|authorization)["']?\s*(?:[:=]|\s)\s*["']?)()([A-Za-z0-9+/_.=-]{20,})"#,
                )
                .ok()?,
            })
        })
        .as_ref()
}

/// Replace what looks like a credential in `text`.
#[must_use]
pub fn scrub_text(text: &str) -> Cow<'_, str> {
    Scrubber::default().text(text)
}

/// Pattern scrubbing plus the exact secret values a session holds.
#[derive(Debug, Clone, Default)]
pub struct Scrubber {
    known: Vec<String>,
}

impl Scrubber {
    /// Also remove these exact values, such as the keys loaded from the
    /// keychain. Values too short to be a key are ignored.
    #[must_use]
    pub fn with_known<I, S>(values: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut known: Vec<String> = values
            .into_iter()
            .map(|v| v.as_ref().trim().to_owned())
            .filter(|v| v.chars().count() >= MIN_KNOWN_SECRET_CHARS)
            .collect();
        // Longest first, so a key that contains another is removed whole.
        known.sort_by_key(|v| std::cmp::Reverse(v.len()));
        known.dedup();
        Self { known }
    }

    /// Scrub one string.
    #[must_use]
    pub fn text<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let mut out = Cow::Borrowed(text);
        for secret in &self.known {
            if out.contains(secret.as_str()) {
                out = Cow::Owned(out.replace(secret.as_str(), REDACTED));
            }
        }
        let Some(p) = patterns() else {
            // Without the patterns nothing key-shaped can be told apart, so
            // nothing long and unbroken is kept.
            return Cow::Owned(drop_long_runs(&out));
        };
        // A token is removed only when it looks random: letters and digits
        // mixed. "Bearer authentication" or "key management" stay.
        let keep_label = |caps: &regex_lite::Captures<'_>| {
            let token = caps.get(3).map_or("", |m| m.as_str());
            let whole = caps.get(0).map_or("", |m| m.as_str());
            if looks_random(token) {
                let label = caps.get(1).map_or("", |m| m.as_str());
                let gap = caps.get(2).map_or("", |m| m.as_str());
                format!("{label}{gap}{REDACTED}")
            } else {
                whole.to_owned()
            }
        };
        for re in [&p.bearer, &p.labelled] {
            if re.is_match(&out) {
                out = Cow::Owned(re.replace_all(&out, keep_label).into_owned());
            }
        }
        if p.prefixed.is_match(&out) {
            out = Cow::Owned(p.prefixed.replace_all(&out, REDACTED).into_owned());
        }
        out
    }

    /// Scrub every string in a JSON value, keys of objects included.
    pub fn value(&self, value: &mut Value) {
        match value {
            Value::String(s) => {
                if let Cow::Owned(clean) = self.text(s) {
                    *s = clean;
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|v| self.value(v)),
            Value::Object(map) => {
                let entries = std::mem::take(map);
                for (key, mut v) in entries {
                    self.value(&mut v);
                    map.insert(self.text(&key).into_owned(), v);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }

    /// Scrub a string in place.
    pub fn string(&self, s: &mut String) {
        if let Cow::Owned(clean) = self.text(s) {
            *s = clean;
        }
    }
}

/// Letters and digits mixed, as in a generated key.
fn looks_random(token: &str) -> bool {
    token.chars().any(|c| c.is_ascii_digit()) && token.chars().any(|c| c.is_ascii_alphabetic())
}

/// Fallback when the patterns could not be built: every unbroken run of 32 or
/// more key-like characters is removed.
fn drop_long_runs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if run.chars().count() >= 32 {
            out.push_str(REDACTED);
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '/' | '=' | '.') {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}
