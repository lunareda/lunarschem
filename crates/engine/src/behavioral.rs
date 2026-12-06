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

#[cfg(test)]
mod tests {
    use ferroschem_sim::{NativeNgspiceBackend, SimBackend, SimRequest};
    use serde_json::{Value, json};

    use crate::{EngineError, Session};

    #[test]
    fn presets_and_validate_commands_cover_categories_and_reject_unsafe_exprs()
    -> Result<(), EngineError> {
        let mut s = Session::new();
        let all = s.execute("sim.behavioral.presets", &json!({}))?;
        let presets = all["presets"]
            .as_array()
            .ok_or_else(|| EngineError::InvalidParams("expected presets array".into()))?;
        assert!(presets.len() >= 8);
        let symbols = all["symbols"]
            .as_array()
            .ok_or_else(|| EngineError::InvalidParams("expected symbols array".into()))?;
        assert_eq!(symbols.len(), 4);

        let filtered = s.execute(
            "sim.behavioral.presets",
            &json!({ "category": "Nonlinear" }),
        )?;
        let filtered_presets = filtered["presets"]
            .as_array()
            .ok_or_else(|| EngineError::InvalidParams("expected filtered presets array".into()))?;
        assert!(filtered_presets.len() >= 2);
        assert!(
            filtered_presets
                .iter()
                .all(|p| p["category"] == json!("Nonlinear"))
        );

        let ok = s.execute(
            "sim.behavioral.validate",
            &json!({ "expr": "V = {gain} * V(inp, inm)" }),
        )?;
        assert_eq!(ok["valid"], json!(true));
        assert_eq!(ok["kind"], json!("voltage"));
        assert_eq!(ok["referenced_nodes"], json!(["inm", "inp"]));
        assert_eq!(ok["referenced_params"], json!(["gain"]));

        let bad = s.execute("sim.behavioral.validate", &json!({ "expr": "V = `id`" }))?;
        assert_eq!(bad["valid"], json!(false));
        Ok(())
    }

    #[test]
    fn behavioral_place_places_preset_supports_undo_and_rejects_unsafe_func()
    -> Result<(), EngineError> {
        let mut s = Session::new();
        let placed = s.execute(
            "sim.behavioral.place",
            &json!({
                "pos": [80.0, 40.0],
                "preset": "soft_limiter",
                "name": "BLIM"
            }),
        )?;
        assert_eq!(placed["symbol"], json!("devices/bsource.sym"));
        assert_eq!(placed["name"], json!("BLIM"));

        let spice = s.execute("netlist.spice", &json!({ "top_name": "beh_test" }))?;
        let deck = spice["spice"].as_str().unwrap_or("");
        assert!(deck.contains("BLIM"), "missing BLIM in:\n{deck}");
        assert!(
            deck.contains("tanh(10 * V(inp, inm))"),
            "missing func in:\n{deck}"
        );

        s.execute("edit.undo", &Value::Null)?;
        let after_undo = s.execute("doc.instances", &Value::Null)?;
        assert_eq!(after_undo.as_array().map_or(99, Vec::len), 0);

        let err = s.execute(
            "sim.behavioral.place",
            &json!({
                "pos": [0.0, 0.0],
                "func": "V = 1\n.control\nshell id\n.endc"
            }),
        );
        assert!(matches!(err, Err(EngineError::InvalidParams(_))));

        let bad_param = s.execute(
            "sim.behavioral.place",
            &json!({
                "pos": [0.0, 0.0],
                "symbol": "devices/bsource_diff.sym",
                "props": { "gain": "`whoami`" }
            }),
        );
        assert!(matches!(bad_param, Err(EngineError::InvalidParams(_))));
        Ok(())
    }

    #[test]
    fn multipin_behavioral_blocks_netlist_and_optionally_simulate_in_ngspice()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut s = Session::new();
        // Differential amplifier driving OUTP/OUTM and ideal comparator sensing INP/0.
        s.execute(
            "sim.behavioral.place",
            &json!({
                "pos": [120.0, 0.0],
                "symbol": "devices/bsource_diff.sym",
                "name": "BDIFF",
                "props": { "gain": "10" }
            }),
        )?;
        s.execute(
            "sim.behavioral.place",
            &json!({
                "pos": [280.0, 0.0],
                "symbol": "devices/comparator_ideal.sym",
                "name": "BCMP",
                "props": { "vlow": "0", "vhigh": "3.3", "gain": "100" }
            }),
        )?;
        s.execute(
            "sim.behavioral.place",
            &json!({
                "pos": [440.0, 0.0],
                "symbol": "devices/bsource_limiter.sym",
                "name": "BLIM",
                "props": { "vcm": "1.65", "vswing": "1.65", "gain": "5" }
            }),
        )?;

        // Wire pins of BDIFF: inp=(-40,-20)->(80,-20), inm=(-40,20)->(80,20),
        // outp=(40,-20)->(160,-20), outm=(40,20)->(160,20)
        s.execute(
            "sch.wire.add",
            &json!({ "a": [40.0, -20.0], "b": [80.0, -20.0], "lab": "INP" }),
        )?;
        s.execute(
            "sch.wire.add",
            &json!({ "a": [40.0, 20.0], "b": [80.0, 20.0], "lab": "0" }),
        )?;
        s.execute(
            "sch.wire.add",
            &json!({ "a": [160.0, -20.0], "b": [200.0, -20.0], "lab": "DIFF_OUT" }),
        )?;
        s.execute(
            "sch.wire.add",
            &json!({ "a": [160.0, 20.0], "b": [200.0, 20.0], "lab": "0" }),
        )?;
        // BCMP at (280,0): inp=(240,-20), inm=(240,20), out=(320,0)
        s.execute(
            "sch.wire.add",
            &json!({ "a": [220.0, -20.0], "b": [240.0, -20.0], "lab": "INP" }),
        )?;
        s.execute(
            "sch.wire.add",
            &json!({ "a": [220.0, 20.0], "b": [240.0, 20.0], "lab": "0" }),
        )?;
        s.execute(
            "sch.wire.add",
            &json!({ "a": [320.0, 0.0], "b": [360.0, 0.0], "lab": "CMP_OUT" }),
        )?;
        // BLIM at (440,0): in=(400,0), out=(480,0), ref=(440,30)
        s.execute(
            "sch.wire.add",
            &json!({ "a": [380.0, 0.0], "b": [400.0, 0.0], "lab": "INP" }),
        )?;
        s.execute(
            "sch.wire.add",
            &json!({ "a": [480.0, 0.0], "b": [520.0, 0.0], "lab": "LIM_OUT" }),
        )?;
        s.execute(
            "sch.wire.add",
            &json!({ "a": [440.0, 30.0], "b": [440.0, 60.0], "lab": "0" }),
        )?;

        // Drive INP = 0.25V with a voltage source so ngspice can solve OP.
        s.execute(
            "sch.instance.place",
            &json!({
                "symbol": "devices/vsource.sym",
                "pos": [0.0, 0.0],
                "props": { "name": "V1", "value": "0.25" }
            }),
        )?;
        s.execute(
            "sch.wire.add",
            &json!({ "a": [0.0, -30.0], "b": [0.0, -40.0], "lab": "INP" }),
        )?;
        s.execute(
            "sch.wire.add",
            &json!({ "a": [0.0, 30.0], "b": [0.0, 40.0], "lab": "0" }),
        )?;

        let prepared = s.execute("sim.prepare", &json!({ "top_name": "beh_multipin" }))?;
        let deck = prepared["deck"].as_str().ok_or("missing deck")?;
        assert!(
            deck.contains("BDIFF DIFF_OUT 0 V=(10)*V(INP,0)"),
            "unexpected deck:\n{deck}"
        );
        assert!(
            deck.contains("BCMP CMP_OUT 0 V=(0)+((3.3)-(0))*(0.5+0.5*tanh((100)*(V(INP)-V(0))))"),
            "unexpected deck:\n{deck}"
        );
        assert!(
            deck.contains("BLIM LIM_OUT 0 V=(1.65)+(1.65)*tanh((5)*V(INP,0))"),
            "unexpected deck:\n{deck}"
        );

        let backend = NativeNgspiceBackend::default();
        if backend.probe_version().is_ok() {
            let out = backend.run(&SimRequest {
                deck: deck.to_owned(),
                timeout_ms: 5_000,
                working_dir: None,
                extra_files: Vec::new(),
                spiceinit: None,
            })?;
            let ds = ferroschem_sim::parse_raw_bytes(&out.raw_bytes)?;
            let plot = ds.plots.first().ok_or("missing OP plot")?;
            let diff_v = plot
                .signals
                .iter()
                .find(|sig| sig.name.eq_ignore_ascii_case("v(diff_out)"))
                .and_then(|s| s.data.real_at(0));
            let cmp_v = plot
                .signals
                .iter()
                .find(|sig| sig.name.eq_ignore_ascii_case("v(cmp_out)"))
                .and_then(|s| s.data.real_at(0));
            assert!(
                (diff_v.unwrap_or(0.0) - 2.5).abs() < 1e-6,
                "diff_v={diff_v:?}"
            );
            assert!((cmp_v.unwrap_or(0.0) - 3.3).abs() < 1e-3, "cmp_v={cmp_v:?}");
        }
        Ok(())
    }
}
