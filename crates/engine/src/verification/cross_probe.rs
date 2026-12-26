// SPDX-License-Identifier: GPL-3.0-or-later
//! The open schematic and a layout side by side: the netlist to find in the layout, and which sheet
//! and which of its objects a name of that netlist is.

use std::sync::Arc;

use lunarlayout::circuit::{Tree, same_device};
use serde_json::{Value, json};

use crate::sheet::SimMark;
use crate::{EngineError, Session};

/// The netlist of the whole document, from the top sheet down.
#[derive(Debug, Clone)]
pub struct CrossProbe {
    netlist: Arc<str>,
    tree: Tree,
    mark: SimMark,
}

impl CrossProbe {
    #[must_use]
    pub const fn netlist(&self) -> &Arc<str> {
        &self.netlist
    }

    /// How sheets and their names go with the netlist.
    #[must_use]
    pub const fn tree(&self) -> &Tree {
        &self.tree
    }
}

impl Session {
    /// The document's netlist for finding its parts in a layout: `last` while nothing has changed.
    ///
    /// # Errors
    /// When the document is no schematic, or has no netlist.
    pub fn cross_probe(&mut self, last: Option<CrossProbe>) -> Result<CrossProbe, EngineError> {
        let mark = self.current_sim_mark();
        if let Some(last) = last.filter(|l| l.mark == mark) {
            return Ok(last);
        }
        // The simulation form, which has the size of every device for all PDKs.
        let out = self.cmd_netlist_spice(&json!({
            "lvs_ignore": true, "top_is_subckt": true, "whole_document": true,
            "hdl_cells": true
        }))?;
        let spice = out.get("spice").and_then(Value::as_str).unwrap_or_default();
        Ok(CrossProbe {
            tree: Tree::read(spice),
            netlist: spice.into(),
            mark,
        })
    }

    /// The instance of the sheet shown that the netlist calls `name`, with or without the letter
    /// SPICE puts in front.
    #[must_use]
    pub fn instance_in_netlist(&self, name: &str) -> Option<usize> {
        let sch = self.document.as_schematic()?;
        let named = |same: &dyn Fn(&str) -> bool| {
            let mut all = sch.instances.iter();
            all.position(|i| i.instance_name().is_some_and(same))
        };
        named(&|own| own.eq_ignore_ascii_case(name)).or_else(|| {
            named(&|own| {
                let bits = lunarschem_netlist::expand_label(own);
                bits.is_ok_and(|bits| bits.items.iter().any(|bit| same_device(bit, name)))
            })
        })
    }
}
