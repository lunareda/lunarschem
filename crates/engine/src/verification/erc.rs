// SPDX-License-Identifier: GPL-3.0-or-later
//! Electrical Rule Check (`erc.run`) engine command adapter over `lunarschem_netlist::erc`.

use lunarschem_netlist::{ErcOptions, run_erc, run_erc_hierarchical};
use serde_json::{Value, json};

use crate::{EngineError, Session, parse_bool_param, parse_f64_param};

impl Session {
    pub(crate) fn cmd_erc_run(&mut self, params: &Value) -> Result<Value, EngineError> {
        if self.document.as_schematic().is_none() {
            return Err(EngineError::InvalidParams(
                "`erc.run` requires an active schematic document".into(),
            ));
        }
        self.ensure_all_sheet_symbols_loaded();
        let Some(sch) = self.document.as_schematic() else {
            return Err(EngineError::InvalidParams(
                "`erc.run` requires an active schematic document".into(),
            ));
        };

        let hierarchy = parse_bool_param(params, "hierarchy", false)?;
        let check_grid_flag = parse_bool_param(params, "check_grid", false)?;
        let strict_drivers = parse_bool_param(params, "strict_drivers", false)?;
        let grid_spacing = parse_f64_param(params, "grid_spacing", self.grid_spacing)?;
        if check_grid_flag && grid_spacing <= 0.0 {
            return Err(EngineError::InvalidParams(
                "`grid_spacing` must be > 0".into(),
            ));
        }

        let opts = ErcOptions {
            hierarchy,
            check_grid: check_grid_flag.then_some(grid_spacing),
            strict_drivers,
            ..ErcOptions::default()
        };

        let sheet_name = self.document_name.as_deref().unwrap_or("top.lsch");
        let resolver = self.resolver();
        let report = if hierarchy {
            run_erc_hierarchical(sch, &resolver, None, sheet_name, &opts)?
        } else {
            run_erc(sch, &resolver, None, sheet_name, &opts)?
        };

        serde_json::to_value(&report)
            .map_err(|e| EngineError::InvalidParams(format!("failed to serialize ERC report: {e}")))
            .map(|mut v| {
                if let Some(obj) = v.as_object_mut() {
                    obj.insert("revision".to_owned(), json!(self.revision()));
                    obj.insert(
                        "document_revision".to_owned(),
                        json!(self.document_revision()),
                    );
                }
                v
            })
    }
}
