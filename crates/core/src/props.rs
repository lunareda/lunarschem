// SPDX-License-Identifier: GPL-3.0-or-later
//! Deterministic, insertion-ordered key-value [`Properties`].

use serde::{Deserialize, Serialize};

/// A single key-value attribute entry inside [`Properties`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Property {
    pub key: String,
    pub value: String,
}

/// An insertion-ordered key-value property map attached to a document, pin, wire,
/// instance, or graphic shape.
///
/// Preserves the exact order in which keys were added (critical for subcircuit
/// parameter lists in SPICE/Verilog netlisting and clean diffs across all file
/// formats), while updating existing keys in place when [`Properties::set`] is called.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Properties {
    entries: Vec<Property>,
}

impl Properties {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Look up a property value by key (e.g. `props.get("name")` or `props.get("value")`).
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|entry| entry.key == key)
            .map(|entry| entry.value.as_str())
    }

    /// Insert a new key-value pair at the end, or update the value in place if `key`
    /// already exists (preserving its position in the property order).
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) {
        let key = key.into();
        let value = value.into();
        if let Some(existing) = self.entries.iter_mut().find(|entry| entry.key == key) {
            existing.value = value;
        } else {
            self.entries.push(Property { key, value });
        }
    }

    /// Insert a pair read from a file. Of a repeated key the first value counts, as in xschem.
    pub fn set_if_absent(&mut self, key: impl Into<String>, value: impl Into<String>) {
        let key = key.into();
        if self.get(&key).is_none() {
            self.entries.push(Property {
                key,
                value: value.into(),
            });
        }
    }

    /// Remove a key-value pair by key, returning its previous value if present,
    /// while preserving the relative order of all remaining entries.
    pub fn remove(&mut self, key: &str) -> Option<String> {
        let idx = self.entries.iter().position(|entry| entry.key == key)?;
        Some(self.entries.remove(idx).value)
    }

    /// Iterate over `(&str, &str)` key-value pairs in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries
            .iter()
            .map(|entry| (entry.key.as_str(), entry.value.as_str()))
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Parse an xschem `template="..."` string (e.g. `"name=R1\nvalue=1k\n..."`) into
/// ordered key-value [`Properties`] without depending on `crates/format`.
#[must_use]
pub fn parse_template_props(template: &str) -> Properties {
    let mut props = Properties::new();
    let mut rest = template;

    while !rest.is_empty() {
        rest = rest.trim_start_matches(char::is_whitespace);
        if rest.is_empty() {
            break;
        }

        let key_end = rest
            .find(|c: char| c == '=' || c.is_whitespace())
            .unwrap_or(rest.len());
        let key = &rest[..key_end];
        rest = &rest[key_end..];

        if !rest.starts_with('=') {
            if !key.is_empty() {
                props.set_if_absent(key, "");
            }
            continue;
        }
        rest = &rest[1..];
        // `key= value` is allowed, as in a property block. `key=` before another pair is empty.
        let next = rest.trim_start_matches(char::is_whitespace);
        let word_end = next.find(char::is_whitespace).unwrap_or(next.len());
        if next.starts_with('"') || !next[..word_end].contains('=') {
            rest = next;
        }

        let (value, after) = if let Some(quoted_rest) = rest.strip_prefix('"') {
            read_quoted_template_value(quoted_rest)
        } else {
            let val_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            (rest[..val_end].to_owned(), &rest[val_end..])
        };

        if !key.is_empty() {
            props.set_if_absent(key, value);
        }
        rest = after;
    }

    props
}

fn read_quoted_template_value(input: &str) -> (String, &str) {
    let mut out = String::new();
    let mut escape = false;
    for (idx, ch) in input.char_indices() {
        if escape {
            out.push(ch);
            escape = false;
            continue;
        }
        if ch == '\\' {
            escape = true;
            continue;
        }
        if ch == '"' {
            return (out, &input[idx + 1..]);
        }
        out.push(ch);
    }
    (out, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn properties_preserve_insertion_order_and_update_in_place() {
        let mut props = Properties::new();
        props.set("name", "M1");
        props.set("W", "10u");
        props.set("L", "0.18u");
        props.set("nf", "1");

        // Updating "W" in place must not move it to the end.
        props.set("W", "20u");

        let pairs: Vec<(&str, &str)> = props.iter().collect();
        assert_eq!(
            pairs,
            vec![("name", "M1"), ("W", "20u"), ("L", "0.18u"), ("nf", "1")]
        );
        assert_eq!(props.remove("L"), Some("0.18u".into()));
        assert_eq!(props.len(), 3);
    }

    #[test]
    fn parses_template_props_with_newlines_and_quotes() {
        let props = parse_template_props(
            "name=l1 model= dac_buff empty=\nname=l2 author=\"Stefan Schippers\"\nvalue=\"6.386\n+ TC1=0.1\"",
        );
        assert_eq!(props.get("name"), Some("l1"));
        assert_eq!(props.get("model"), Some("dac_buff"));
        assert_eq!(props.get("empty"), Some(""));
        assert_eq!(props.get("author"), Some("Stefan Schippers"));
        assert_eq!(props.get("value"), Some("6.386\n+ TC1=0.1"));
    }
}
