// SPDX-License-Identifier: GPL-3.0-or-later
//! The toolbar choices that survive a restart: which tools are on the quick
//! bar and in what order, and whether the quick bar or the whole toolbar is
//! folded away. Stored with the saved panel layout (ADR 0014, ADR 0015).
//!
//! Reading never fails: unknown tool ids are dropped, and an empty or damaged
//! list, or another version, gives the defaults.

use serde_json::{Value, json};

use crate::shell::tools::{DEFAULT_QUICK_BAR, TOOLS, ToolGroup, tool};

const TOOLBAR_PREFS_VERSION: u64 = 1;
/// Entries looked at, so that a huge list costs nothing.
const MAX_ENTRIES: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolbarPrefs {
    /// Tool ids on the quick bar, in order.
    pub quick_bar: Vec<String>,
    pub quick_bar_shown: bool,
    /// Folded to a small card at the top edge.
    pub collapsed: bool,
}

impl Default for ToolbarPrefs {
    fn default() -> Self {
        Self {
            quick_bar: DEFAULT_QUICK_BAR
                .iter()
                .map(|id| (*id).to_owned())
                .collect(),
            quick_bar_shown: true,
            collapsed: false,
        }
    }
}

impl ToolbarPrefs {
    /// Read stored choices, keeping whatever of them makes sense.
    #[must_use]
    pub fn from_value(value: &Value) -> Self {
        let mut prefs = Self::default();
        if value.get("version").and_then(Value::as_u64) != Some(TOOLBAR_PREFS_VERSION) {
            return prefs;
        }
        let mut quick: Vec<String> = Vec::new();
        let entries = value.get("quick_bar").and_then(Value::as_array);
        for id in entries.into_iter().flatten().take(MAX_ENTRIES) {
            if let Some(id) = id.as_str()
                && tool(id).is_some_and(|t| t.quick())
                && !quick.iter().any(|known| known == id)
            {
                quick.push(id.to_owned());
            }
        }
        if !quick.is_empty() {
            prefs.quick_bar = quick;
        }
        if let Some(shown) = value.get("quick_bar_shown").and_then(Value::as_bool) {
            prefs.quick_bar_shown = shown;
        }
        if let Some(collapsed) = value.get("collapsed").and_then(Value::as_bool) {
            prefs.collapsed = collapsed;
        }
        prefs
    }

    #[must_use]
    pub fn to_value(&self) -> Value {
        json!({
            "version": TOOLBAR_PREFS_VERSION,
            "quick_bar": self.quick_bar,
            "quick_bar_shown": self.quick_bar_shown,
            "collapsed": self.collapsed,
        })
    }

    /// Groups on the quick bar, in the order their first tool appears.
    #[must_use]
    pub fn group_order(&self) -> Vec<ToolGroup> {
        let mut order = Vec::new();
        for id in &self.quick_bar {
            if let Some(t) = tool(id)
                && !order.contains(&t.group)
            {
                order.push(t.group);
            }
        }
        order
    }

    #[must_use]
    pub fn has(&self, id: &str) -> bool {
        self.quick_bar.iter().any(|known| known == id)
    }

    /// Put a tool on the quick bar or take it off.
    pub fn set(&mut self, id: &str, on: bool) {
        if on == self.has(id) || tool(id).is_none_or(|t| !t.quick()) {
            return;
        }
        if on {
            self.quick_bar.push(id.to_owned());
            self.regroup(&self.group_order());
        } else {
            self.quick_bar.retain(|known| known != id);
        }
    }

    /// Move a group one place earlier (`up`) or later on the quick bar.
    pub fn move_group(&mut self, group: ToolGroup, up: bool) {
        let mut order = self.group_order();
        let Some(index) = order.iter().position(|g| *g == group) else {
            return;
        };
        let other = if up {
            index.checked_sub(1)
        } else {
            Some(index + 1).filter(|i| *i < order.len())
        };
        if let Some(other) = other {
            order.swap(index, other);
            self.regroup(&order);
        }
    }

    /// Lay the quick bar out group by group in `order`, tools in table order.
    fn regroup(&mut self, order: &[ToolGroup]) {
        let mut out = Vec::with_capacity(self.quick_bar.len());
        for group in order {
            for t in TOOLS.iter().filter(|t| t.group == *group) {
                if self.has(t.id) {
                    out.push(t.id.to_owned());
                }
            }
        }
        self.quick_bar = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_or_foreign_stored_choices_fall_back_to_defaults() {
        let defaults = ToolbarPrefs::default();
        assert_eq!(ToolbarPrefs::from_value(&json!("junk")), defaults);
        assert_eq!(
            ToolbarPrefs::from_value(&json!({"version": 99, "collapsed": true})),
            defaults
        );
        let odd = ToolbarPrefs::from_value(&json!({
            "version": 1,
            "quick_bar": ["no.such.tool", 7, "edit.copy"],
            "collapsed": "yes",
        }));
        assert_eq!(odd, defaults);
        let kept = ToolbarPrefs::from_value(&json!({
            "version": 1,
            "quick_bar": ["sim.run", "bogus", "tool.wire", "sim.run"],
            "quick_bar_shown": false,
        }));
        assert_eq!(kept.quick_bar, vec!["sim.run", "tool.wire"]);
        assert!(!kept.quick_bar_shown);
        assert_eq!(ToolbarPrefs::from_value(&kept.to_value()), kept);
    }
}
