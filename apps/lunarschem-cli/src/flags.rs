// SPDX-License-Identifier: GPL-3.0-or-later
//! A small reader for `--name value` arguments, shared by the layout and verification subcommands.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// Arguments sorted into positional ones, flags with values and plain switches.
#[derive(Debug, Default)]
pub(crate) struct Flags {
    pub(crate) positional: Vec<String>,
    values: BTreeMap<String, Vec<String>>,
    switches: Vec<String>,
}

/// `text` from the engine with its parameters named as the options of the command line.
pub(crate) fn with_flag_names(text: &str) -> String {
    [
        ("`port_map`", "`--port`"),
        ("`includes`", "`--include`"),
        ("`black_boxes`", "`--black-box`"),
        ("`layouts`", "`--layout`"),
        ("`deck_options`", "`--deck-option`"),
        ("Give `top`", "Give `--top`"),
    ]
    .iter()
    .fold(text.to_owned(), |text, (param, flag)| {
        text.replace(param, flag)
    })
}

impl Flags {
    /// `with_value` and `switches` name every accepted flag, so a typing mistake is an error.
    pub(crate) fn parse(
        args: &[String],
        with_value: &[&str],
        switches: &[&str],
    ) -> Result<Self, String> {
        let mut out = Self::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let Some(name) = arg.strip_prefix("--").or(match arg.as_str() {
                "-o" => Some("output"),
                _ => None,
            }) else {
                if arg.starts_with('-') && arg.len() > 1 {
                    return Err(format!("unknown flag `{arg}`"));
                }
                out.positional.push(arg.clone());
                continue;
            };
            if switches.contains(&name) {
                out.switches.push(name.to_owned());
            } else if with_value.contains(&name) {
                let value = args
                    .next()
                    .ok_or_else(|| format!("missing value after `--{name}`"))?;
                out.values
                    .entry(name.to_owned())
                    .or_default()
                    .push(value.clone());
            } else {
                return Err(format!("unknown flag `--{name}`"));
            }
        }
        Ok(out)
    }

    pub(crate) fn has(&self, switch: &str) -> bool {
        self.switches.iter().any(|s| s == switch)
    }

    pub(crate) fn all(&self, name: &str) -> &[String] {
        self.values.get(name).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn one(&self, name: &str) -> Option<&str> {
        self.all(name).last().map(String::as_str)
    }

    /// Copy text flags into command parameters, with `-` turned into `_`.
    pub(crate) fn copy_text(&self, names: &[&str], params: &mut Map<String, Value>) {
        for name in names {
            if let Some(v) = self.one(name) {
                params.insert(name.replace('-', "_"), Value::from(v));
            }
        }
    }

    pub(crate) fn number(&self, name: &str) -> Result<Option<f64>, String> {
        self.one(name)
            .map(|v| {
                v.parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| format!("`--{name}` needs a number, not `{v}`"))
            })
            .transpose()
    }
}
