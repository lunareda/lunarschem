// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 1 behavioral `B`-source engine commands (`sim.behavioral.*`): preset
//! discovery, live expression validation, and safe schematic block placement.

use ferroschem_sim::{
    BehavioralSeverity, behavioral_presets, find_behavioral_preset, format_behavioral_summary,
    validate_bsource_expr,
};
use serde_json::{Map, Value, json};

use crate::{EngineError, Session};

const BEHAVIORAL_SYMBOL_IDS: &[&str] = &[
    "devices/bsource.sym",
    "devices/bsource_diff.sym",
    "devices/comparator_ideal.sym",
    "devices/bsource_limiter.sym",
];

impl Session {
    pub(crate) fn cmd_sim_behavioral_presets(&self, params: &Value) -> Result<Value, EngineError> {
        let category_filter = match params.get("category") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .ok_or_else(|| {
                        EngineError::InvalidParams("`category` must be a string".into())
                    })?
                    .trim(),
            ),
        };

        let presets: Vec<Value> = behavioral_presets()
            .iter()
            .filter(|preset| {
                category_filter
                    .is_none_or(|cat| cat.is_empty() || preset.category.eq_ignore_ascii_case(cat))
            })
            .map(|preset| {
                json!({
                    "id": preset.id,
                    "label": preset.label,
                    "category": preset.category,
                    "symbol_id": preset.symbol_id,
                    "kind": preset.kind,
                    "func": preset.func,
                    "description": preset.description,
                })
            })
            .collect();

        Ok(json!({
            "presets": presets,
            "symbols": BEHAVIORAL_SYMBOL_IDS,
        }))
    }

    pub(crate) fn cmd_sim_behavioral_validate(&self, params: &Value) -> Result<Value, EngineError> {
        let expr = params
            .get("expr")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `expr`".into()))?;
        let validation = validate_bsource_expr(expr);
        let summary = format_behavioral_summary(&validation);
        Ok(json!({
            "valid": validation.valid,
            "kind": validation.kind,
            "normalized_spice": validation.normalized_spice,
            "referenced_nodes": validation.referenced_nodes,
            "referenced_params": validation.referenced_params,
            "diagnostics": validation.diagnostics,
            "summary": summary,
        }))
    }

    pub(crate) fn cmd_sim_behavioral_place(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        if self.document.as_schematic().is_none() {
            return Err(EngineError::InvalidParams(
                "active document is not a schematic".into(),
            ));
        }

        let preset = match params.get("preset") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let id = v.as_str().ok_or_else(|| {
                    EngineError::InvalidParams("`preset` must be a string".into())
                })?;
                let found = find_behavioral_preset(id).ok_or_else(|| {
                    EngineError::InvalidParams(format!("unknown behavioral preset `{id}`"))
                })?;
                Some(found)
            }
        };

        let symbol = match params.get("symbol") {
            None | Some(Value::Null) => preset.map_or("devices/bsource.sym", |p| p.symbol_id),
            Some(v) => v.as_str().filter(|s| !s.is_empty()).ok_or_else(|| {
                EngineError::InvalidParams("`symbol` must be a non-empty string".into())
            })?,
        };

        let explicit_func = match params.get("func") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .ok_or_else(|| EngineError::InvalidParams("`func` must be a string".into()))?,
            ),
        };
        let explicit_name = match params.get("name") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_str().filter(|s| !s.is_empty()).ok_or_else(|| {
                EngineError::InvalidParams("`name` must be a non-empty string".into())
            })?),
        };

        let mut merged_props = Map::new();
        if let Some(raw_props) = params.get("props")
            && !raw_props.is_null()
        {
            let obj = raw_props.as_object().ok_or_else(|| {
                EngineError::InvalidParams("`props` must be a JSON object".into())
            })?;
            for (k, v) in obj {
                let val_str = v.as_str().ok_or_else(|| {
                    EngineError::InvalidParams(format!("`props.{k}` must be a string"))
                })?;
                merged_props.insert(k.clone(), Value::String(val_str.to_owned()));
            }
        }

        let effective_func = explicit_func
            .map(str::to_owned)
            .or_else(|| {
                merged_props
                    .get("func")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .or_else(|| preset.map(|p| p.func.to_owned()));

        if let Some(func_expr) = effective_func {
            let validation = validate_bsource_expr(&func_expr);
            if !validation.valid {
                let errors: Vec<&str> = validation
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity == BehavioralSeverity::Error)
                    .map(|d| d.message.as_str())
                    .collect();
                return Err(EngineError::InvalidParams(format!(
                    "invalid behavioral equation: {}",
                    errors.join("; ")
                )));
            }
            merged_props.insert("func".to_owned(), Value::String(func_expr));
        } else if symbol == "devices/bsource.sym" {
            let default_func = "V=1";
            let _ = validate_bsource_expr(default_func);
            merged_props.insert("func".to_owned(), Value::String(default_func.to_owned()));
        } else {
            // Validate non-func parameters (gain, vlow, vhigh, etc.) on multi-pin behavioral blocks.
            for (k, v) in &merged_props {
                if let Some(s) = v.as_str() {
                    let probe = validate_bsource_expr(&format!("V=({s})"));
                    if !probe.valid {
                        let msg = probe
                            .diagnostics
                            .first()
                            .map_or("unsafe behavioral parameter", |d| d.message.as_str());
                        return Err(EngineError::InvalidParams(format!(
                            "invalid behavioral parameter `{k}`: {msg}"
                        )));
                    }
                }
            }
        }

        if let Some(name) = explicit_name {
            merged_props.insert("name".to_owned(), Value::String(name.to_owned()));
        }

        let mut place_params = Map::new();
        place_params.insert("symbol".to_owned(), Value::String(symbol.to_owned()));
        if let Some(pos) = params.get("pos") {
            place_params.insert("pos".to_owned(), pos.clone());
        }
        if let Some(rot) = params.get("rot") {
            place_params.insert("rot".to_owned(), rot.clone());
        }
        if let Some(flip) = params.get("flip") {
            place_params.insert("flip".to_owned(), flip.clone());
        }
        if let Some(snap) = params.get("snap") {
            place_params.insert("snap".to_owned(), snap.clone());
        }
        if !merged_props.is_empty() {
            place_params.insert("props".to_owned(), Value::Object(merged_props));
        }

        self.cmd_sch_instance_place(&Value::Object(place_params))
    }
}
