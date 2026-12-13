// SPDX-License-Identifier: GPL-3.0-or-later
//! Connect rules: which logic family a converter between an analog net and a Verilog or VHDL
//! block uses.
//!
//! The ideas follow the open Verilog-AMS standard: a rule picks the interface element's levels
//! by the boundary net and the block pin's direction. A rule is chosen, most specific first, by
//! the block instance's `connect_rule` property, then by the first rule in the project whose
//! `nets` patterns match the net (`*` for any run of characters, `?` for one), and otherwise
//! the block's own `logic_family` applies.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One connect rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectRule {
    pub name: String,
    /// The logic family whose levels the converter takes.
    pub family: String,
    /// Net name patterns this rule covers; empty when it is only chosen by name.
    pub nets: Vec<String>,
    /// `in`, `out`, `inout` or empty for any, seen from the block.
    pub direction: String,
}

impl ConnectRule {
    fn covers(&self, net: &str, direction: &str) -> bool {
        let dir_ok = self.direction.trim().is_empty()
            || self.direction.trim().eq_ignore_ascii_case("any")
            || self.direction.trim().eq_ignore_ascii_case(direction);
        dir_ok && self.nets.iter().any(|p| glob_match(p.trim(), net))
    }
}

/// The family chosen for one converter, and the rule that chose it (empty when none did).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    pub family: String,
    pub rule: String,
}

/// Choose the family for the converter on `net` next to a block pin facing `direction`.
/// Problems (an unknown rule, two rules claiming the net) are added to `warnings`.
pub(crate) fn choose(
    rules: &[ConnectRule],
    instance: &str,
    instance_rule: Option<&str>,
    block_family: &str,
    net: &str,
    direction: &str,
    warnings: &mut Vec<String>,
) -> Choice {
    if let Some(wanted) = instance_rule.map(str::trim).filter(|r| !r.is_empty()) {
        if let Some(rule) = rules.iter().find(|r| r.name == wanted) {
            return Choice {
                family: rule.family.clone(),
                rule: rule.name.clone(),
            };
        }
        push_once(
            warnings,
            format!(
                "`{instance}` names connect rule `{wanted}`, which the project does not define"
            ),
        );
    }
    let claiming: Vec<&ConnectRule> = rules.iter().filter(|r| r.covers(net, direction)).collect();
    if let Some(first) = claiming.first() {
        let others: Vec<&str> = claiming
            .iter()
            .skip(1)
            .filter(|r| r.family != first.family)
            .map(|r| r.name.as_str())
            .collect();
        if !others.is_empty() {
            push_once(
                warnings,
                format!(
                    "net `{net}` is claimed by connect rules `{}` and `{}`; `{}` is used",
                    first.name,
                    others.join("`, `"),
                    first.name
                ),
            );
        }
        return Choice {
            family: first.family.clone(),
            rule: first.name.clone(),
        };
    }
    Choice {
        family: block_family.to_owned(),
        rule: String::new(),
    }
}

/// Warn once when `family` is not defined; the default levels are used instead.
pub(crate) fn check_family<T>(
    family: &str,
    families: &BTreeMap<String, T>,
    default_name: &str,
    warnings: &mut Vec<String>,
) {
    if family != default_name && !families.contains_key(family) {
        push_once(
            warnings,
            format!(
                "logic family `{family}` is not defined in the project; the default levels are used"
            ),
        );
    }
}

fn push_once(warnings: &mut Vec<String>, text: String) {
    if !warnings.contains(&text) {
        warnings.push(text);
    }
}

/// `*` matches any run of characters, `?` one character; everything else matches itself.
#[must_use]
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        match p.get(pi) {
            Some('*') => {
                star = Some((pi, ti));
                pi += 1;
            }
            Some(&c) if c == '?' || Some(&c) == t.get(ti) => {
                pi += 1;
                ti += 1;
            }
            _ => match star {
                Some((sp, st)) => {
                    pi = sp + 1;
                    ti = st + 1;
                    star = Some((sp, st + 1));
                }
                None => return false,
            },
        }
    }
    p.get(pi..)
        .is_some_and(|rest| rest.iter().all(|&c| c == '*'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(name: &str, family: &str, nets: &[&str], direction: &str) -> ConnectRule {
        ConnectRule {
            name: name.into(),
            family: family.into(),
            nets: nets.iter().map(|n| (*n).to_owned()).collect(),
            direction: direction.into(),
        }
    }

    #[test]
    fn patterns_match_like_file_names() {
        assert!(glob_match("pad*", "pad_a"));
        assert!(glob_match("q[?]", "q[3]"));
        assert!(glob_match("*", ""));
        assert!(!glob_match("pad*", "xpad"));
        assert!(glob_match("io_*_n", "io_clk_n"));
        assert!(!glob_match("io_*_n", "io_clk_p"));
    }

    #[test]
    fn the_instance_rule_wins_then_the_first_matching_net_rule() {
        let rules = vec![
            rule("io", "io33", &["pad*"], ""),
            rule("core_out", "core", &["pad*"], "out"),
        ];
        let mut w = Vec::new();
        let picked = choose(
            &rules,
            "U1",
            Some("core_out"),
            "default",
            "pad1",
            "in",
            &mut w,
        );
        assert_eq!(picked.family, "core");
        let picked = choose(&rules, "U1", None, "default", "pad1", "in", &mut w);
        assert_eq!(
            (picked.family.as_str(), picked.rule.as_str()),
            ("io33", "io")
        );
        assert!(w.is_empty(), "{w:?}");
        let picked = choose(&rules, "U1", None, "blockfam", "other", "in", &mut w);
        assert_eq!(
            (picked.family.as_str(), picked.rule.as_str()),
            ("blockfam", "")
        );
    }

    #[test]
    fn two_rules_on_one_net_and_unknown_names_are_reported() {
        let rules = vec![
            rule("io", "io33", &["pad*"], ""),
            rule("core_out", "core", &["pad*"], "out"),
        ];
        let mut w = Vec::new();
        let picked = choose(&rules, "U1", Some("nope"), "default", "pad1", "out", &mut w);
        assert_eq!(picked.rule, "io");
        assert!(w.iter().any(|x| x.contains("`nope`")), "{w:?}");
        assert!(
            w.iter()
                .any(|x| x.contains("claimed by connect rules `io` and `core_out`"))
        );
        let families: BTreeMap<String, ()> = BTreeMap::new();
        check_family("io33", &families, "default", &mut w);
        check_family("io33", &families, "default", &mut w);
        assert_eq!(w.iter().filter(|x| x.contains("`io33`")).count(), 1);
    }
}
