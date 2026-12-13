// SPDX-License-Identifier: GPL-3.0-or-later
//! Physical verification commands (`verify.*`).

use std::collections::BTreeMap;
use std::sync::Arc;

use ferroschem_layout_view::{Marker, MarkerShape, Transform};
use ferroschem_verify::{
    DEFAULT_TIMEOUT_MS, DrcOptions, LayoutSource, MAX_TIMEOUT_MS, Pdk, ToolHost, find_pdk,
    load_layout, run_klayout_drc, run_magic_drc,
};
use serde_json::{Value, json};

use crate::layout::optional_str;
use crate::registry::CommandMeta;
use crate::{EngineError, Session, parse_f64_param, parse_u32_param};

/// Violations listed in a result unless `max_markers` says otherwise. Counts are always complete.
const DEFAULT_LISTED: u32 = 200;

/// Parameters every `verify.*` command takes.
fn common_properties() -> serde_json::Map<String, Value> {
    let Value::Object(map) = json!({
        "layout": { "type": "string", "description": "A .gds or .mag file; the loaded layout by default" },
        "cell": { "type": "string", "description": "Cell to check; the top cell by default" },
        "pdk": { "type": "string", "description": "PDK name such as sky130A; $PDK by default" },
        "pdk_root": { "type": "string", "description": "Folder of the PDKs; $PDK_ROOT by default" },
        "timeout_s": { "type": "number", "description": "Stop the tool after this many seconds" }
    }) else {
        return serde_json::Map::new();
    };
    map
}

pub(crate) fn schema(extra: Value) -> Value {
    let mut properties = common_properties();
    if let Value::Object(extra) = extra {
        properties.extend(extra);
    }
    json!({ "type": "object", "properties": properties })
}

pub(crate) fn catalog() -> Vec<CommandMeta> {
    let meta = |id, label, params_schema| CommandMeta {
        id,
        label,
        category: "verify",
        mutates_document: false,
        params_schema,
    };
    let listed =
        json!({ "type": "integer", "minimum": 0, "description": "Most violations to list" });
    let mut all = vec![
        meta(
            "verify.drc.klayout",
            "Run DRC with KLayout",
            schema(json!({
                "max_markers": listed,
                "deck": { "type": "string", "description": "A KLayout DRC deck instead of the PDK's" },
                "deck_options": { "type": "object", "description": "Variables for the deck" }
            })),
        ),
        meta(
            "verify.drc.magic",
            "Run DRC with Magic",
            schema(json!({ "max_markers": listed })),
        ),
        crate::lvs::catalog(),
    ];
    all.extend(crate::pex::catalog());
    all
}

pub(crate) fn invalid(message: impl Into<String>) -> EngineError {
    EngineError::InvalidParams(message.into())
}

/// What a verification command works on.
pub(crate) struct Job {
    pub host: Arc<dyn ToolHost>,
    pub pdk: Pdk,
    pub source: LayoutSource,
    pub cell: String,
    pub timeout_ms: u64,
}

impl Session {
    /// The complete log of the last verification run.
    #[must_use]
    pub fn verify_log(&self) -> Option<&str> {
        self.verify_log.as_deref()
    }

    /// The netlist the last LVS or extraction found in a layout.
    #[must_use]
    pub fn layout_netlist(&self) -> Option<&str> {
        self.layout_netlist.as_deref()
    }

    pub(crate) fn execute_verify(
        &mut self,
        id: &str,
        params: &Value,
    ) -> Result<Value, EngineError> {
        match id {
            "verify.drc.klayout" | "verify.drc.magic" => {
                self.cmd_verify_drc(params, id == "verify.drc.klayout")
            }
            "verify.lvs.run" => self.cmd_verify_lvs(params),
            "verify.pex.extract" => self.cmd_verify_pex_extract(params),
            "verify.pex.simulate" => self.cmd_verify_pex_simulate(params),
            other => Err(EngineError::UnknownCommand(other.to_owned())),
        }
    }

    /// Read the shared parameters and make sure the layout is loaded. Our own reader goes first: it
    /// refuses broken files that the tools would quietly accept in part.
    ///
    /// Without a `cell`, a cell named `preferred` is taken before the top cell.
    pub(crate) fn verify_job(
        &mut self,
        params: &Value,
        preferred: Option<&str>,
    ) -> Result<Job, EngineError> {
        let host = self.require_tool_host()?;
        let pdk = find_pdk(
            host.as_ref(),
            optional_str(params, "pdk")?,
            optional_str(params, "pdk_root")?,
        )?;
        let path = match optional_str(params, "layout")? {
            Some(p) => p.to_owned(),
            None => self
                .loaded_layout()
                .and_then(|l| l.path.clone())
                .ok_or_else(|| invalid("no layout: pass `layout` or run `layout.load` first"))?,
        };
        let source = LayoutSource::find(host.as_ref(), &path)?;
        let seconds = parse_f64_param(params, "timeout_s", ms_to_s(DEFAULT_TIMEOUT_MS))?;
        if !(1.0..=ms_to_s(MAX_TIMEOUT_MS)).contains(&seconds) {
            return Err(invalid(format!(
                "`timeout_s` must be between 1 and {}",
                MAX_TIMEOUT_MS / 1000
            )));
        }
        // The file may have changed since it was loaded, so it is always read again.
        let cell = optional_str(params, "cell")?;
        let layout = load_layout(host.as_ref(), &source, Some(&pdk))?;
        let kept = cell
            .map(str::to_owned)
            .or_else(|| {
                let cells = &layout.cells;
                let same = cells
                    .iter()
                    .find(|c| preferred.is_some_and(|p| p.eq_ignore_ascii_case(&c.name)));
                same.map(|c| c.name.clone())
            })
            .or_else(|| {
                let l = self.loaded_layout()?;
                (l.path.as_deref() == Some(&source.path)).then(|| l.top.clone())
            })
            .filter(|c| cell.is_some() || layout.cell(c).is_some());
        let styles = pdk
            .layer_properties
            .as_deref()
            .and_then(|f| host.read_file(f, 16 * 1024 * 1024).ok())
            .and_then(|b| ferroschem_layout_view::parse_lyp(&String::from_utf8_lossy(&b)).ok())
            .unwrap_or_default();
        self.install_layout(layout, styles, Some(source.path.clone()), kept.as_deref())?;
        let cell = self
            .loaded_layout()
            .map(|l| l.top.clone())
            .unwrap_or_default();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked above
        let timeout_ms = (seconds * 1000.0) as u64;
        Ok(Job {
            host,
            pdk,
            source,
            cell,
            timeout_ms,
        })
    }

    fn cmd_verify_drc(&mut self, params: &Value, klayout: bool) -> Result<Value, EngineError> {
        let listed = parse_u32_param(params, "max_markers", DEFAULT_LISTED)?;
        let options = DrcOptions {
            timeout_ms: 0,
            deck_options: deck_options(params)?,
            deck: optional_str(params, "deck")?.map(str::to_owned),
            own_items: 0,
        };
        let job = self.verify_job(params, None)?;
        let options = DrcOptions {
            timeout_ms: job.timeout_ms,
            own_items: self
                .loaded_layout()
                .and_then(|l| l.layout.cell(&job.cell))
                .map_or(0, |c| c.shapes.len() + c.refs.len()),
            ..options
        };
        let host = job.host.as_ref();
        let report = if klayout {
            run_klayout_drc(host, &job.source, &job.pdk, &job.cell, &options)?
        } else {
            run_magic_drc(host, &job.source, &job.pdk, &job.cell, &options)?
        };
        self.show_markers(&report.markers);
        let first: Vec<&Marker> = report
            .markers
            .iter()
            .filter(|m| !m.waived)
            .take(listed as usize)
            .collect();
        let mut out = serde_json::to_value(&report).map_err(|e| invalid(e.to_string()))?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("pdk".to_owned(), json!(job.pdk.name));
            obj.insert("layout".to_owned(), json!(job.source.path));
            obj.insert("markers".to_owned(), json!(first));
            obj.insert(
                "layout_warnings".to_owned(),
                json!(self.loaded_layout().map(|l| &l.layout.warnings)),
            );
            obj.insert("log_tail".to_owned(), json!(tail(&report.log)));
        }
        self.verify_log = Some(report.log);
        Ok(out)
    }

    /// Keep DRC results for `layout.render`, moved from micrometres in their own cells to database
    /// units of the top cell.
    fn show_markers(&mut self, markers: &[Marker]) {
        let Some(l) = self.layout.as_mut() else {
            return;
        };
        let um = 1.0 / l.layout.dbu_um;
        let mut places: BTreeMap<String, Option<Transform>> = BTreeMap::new();
        let mut out = Vec::new();
        for m in markers.iter().filter(|m| !m.waived) {
            // KLayout adds `:1` and so on when a cell breaks different rules in different places.
            let cell = m.cell.split(':').next().unwrap_or(&m.cell);
            let at = places
                .entry(cell.to_owned())
                .or_insert_with(|| l.hierarchy.first_placement(&l.layout, &l.top, cell));
            let Some(at) = at else { continue };
            let map = |(x, y): (f64, f64)| at.apply(x * um, y * um);
            out.extend(m.shapes.iter().filter_map(|s| match s {
                MarkerShape::Polygon(p) => {
                    Some(MarkerShape::Polygon(p.iter().copied().map(map).collect()))
                }
                MarkerShape::Edges(e) => Some(MarkerShape::Edges(
                    e.iter().map(|[a, b]| [map(*a), map(*b)]).collect(),
                )),
                MarkerShape::Note(_) => None,
            }));
        }
        l.markers = out;
        self.bump_revision();
    }
}

fn deck_options(params: &Value) -> Result<BTreeMap<String, String>, EngineError> {
    let Some(raw) = params.get("deck_options").filter(|v| !v.is_null()) else {
        return Ok(BTreeMap::new());
    };
    let map = raw
        .as_object()
        .ok_or_else(|| invalid("`deck_options` must be an object"))?;
    map.iter()
        .map(|(k, v)| {
            let name_ok = !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            let value = match v {
                Value::String(s) => Some(s.clone()),
                Value::Bool(b) => Some(b.to_string()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            };
            match value {
                Some(value) if name_ok => Ok((k.clone(), value)),
                _ => Err(invalid(format!("`deck_options.{k}` cannot be passed on"))),
            }
        })
        .collect()
}

fn ms_to_s(ms: u64) -> f64 {
    f64::from(u32::try_from(ms).unwrap_or(u32::MAX)) / 1000.0
}

/// The last lines of a log, for a person to read.
pub(crate) fn tail(log: &str) -> String {
    let lines: Vec<&str> = log.lines().collect();
    lines
        .get(lines.len().saturating_sub(40)..)
        .unwrap_or(&[])
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::test_fixtures::{MockSimBackend, sample_ascii_multiplot};
    use ferroschem_verify::{Tool, ToolOutput, ToolRequest, VerifyError};

    /// A PDK, a layout with a cell `sub` placed at (1, 0) um, and a Magic that finds one violation.
    #[derive(Debug)]
    struct FakeTools;

    impl ToolHost for FakeTools {
        fn read_file(&self, path: &str, _max: usize) -> Result<Vec<u8>, VerifyError> {
            match path {
                "/d/top.mag" => Ok(
                    b"magic\ntech sky130A\n<< metal1 >>\nrect 0 0 100 200\n<< end >>\n".to_vec(),
                ),
                p if p.ends_with("sky130A_setup.tcl") => Ok(b"lappend devices rpoly".to_vec()),
                _ => Err(VerifyError::File {
                    path: path.to_owned(),
                    reason: "no such file".to_owned(),
                }),
            }
        }
        fn resolve(&self, path: &str) -> Option<String> {
            (path.starts_with("/d/")
                || path == "/pdk"
                || path == "/pdk/sky130A/libs.tech"
                || path.ends_with("sky130A.magicrc")
                || path.ends_with("sky130A_setup.tcl"))
            .then(|| path.to_owned())
        }
        fn list_dir(&self, path: &str) -> Vec<String> {
            if path == "/pdk" {
                vec!["sky130A".to_owned()]
            } else {
                Vec::new()
            }
        }
        fn var(&self, name: &str) -> Option<String> {
            (name == "PDK_ROOT").then(|| "/pdk".to_owned())
        }
        fn run(&self, request: &ToolRequest) -> Result<ToolOutput, VerifyError> {
            let files: Vec<(&str, &str)> = match request.tool {
                Tool::Netgen => vec![
                    (
                        "comp.out",
                        "Final result: Circuits match uniquely.\nProperty errors were found.\n",
                    ),
                    (
                        "comp.json",
                        r#"[{"name":["top","top"],"devices":[[["r",1]],[["r",1]]],"nets":[2,2],
                            "properties":[[["r:0",[["value","1k"]]],["r:1",[["value","2k"]]]]]}]"#,
                    ),
                ],
                _ if request.outputs.iter().any(|o| o == "layout.spice") => vec![
                    ("ferroschem_result.txt", "done\n"),
                    (
                        "layout.spice",
                        ".subckt top a b\nR0 a b rpoly w=1 l=2\n.ends\n",
                    ),
                ],
                _ => vec![(
                    "ferroschem_result.txt",
                    "rule\tMetal1 width < 0.14um (met1.1)\nbox\t0\t0\t0.1\t1\ndone\n",
                )],
            };
            Ok(ToolOutput {
                exit_code: Some(0),
                log: String::new(),
                files: files
                    .into_iter()
                    .map(|(n, t)| (n.to_owned(), t.as_bytes().to_vec()))
                    .collect(),
                duration_ms: 1,
            })
        }
    }

    #[test]
    fn drc_reports_rules_and_marks_them_in_the_picture() -> Result<(), EngineError> {
        let mut s = Session::new();
        let params = json!({ "layout": "/d/top.mag" });
        assert!(s.execute("verify.drc.magic", &params).is_err(), "no tools");
        s.set_tool_host(Some(Arc::new(FakeTools)));
        let history = s.history().len();
        let report = s.execute("verify.drc.magic", &params)?;
        assert_eq!(report.get("status"), Some(&json!("violations")));
        assert_eq!(report.pointer("/rules/0/rule"), Some(&json!("met1.1")));
        assert_eq!(s.history().len(), history);
        assert_eq!(s.loaded_layout().map(|l| l.markers.len()), Some(1));
        for bad in [
            json!({ "layout": "/d/top.mag", "timeout_s": 0 }),
            json!({ "layout": "/d/top.mag", "pdk": "nope" }),
            json!({ "layout": "/d/top.mag", "deck_options": { "a b": 1 } }),
        ] {
            assert!(s.execute("verify.drc.magic", &bad).is_err(), "{bad}");
        }
        // The KLayout decks need a GDSII file.
        assert!(s.execute("verify.drc.klayout", &params).is_err());
        Ok(())
    }

    #[test]
    fn lvs_names_the_schematic_instance_that_differs() -> Result<(), EngineError> {
        let mut s = Session::new();
        s.set_tool_host(Some(Arc::new(FakeTools)));
        s.execute("doc.new", &json!({ "name": "top.sch" }))?;
        s.execute(
            "sch.instance.place",
            &json!({ "symbol": "devices/res.sym", "pos": [0, 0], "props": { "name": "R1", "value": "2k" } }),
        )?;
        let history = s.history().len();
        let report = s.execute("verify.lvs.run", &json!({ "layout": "/d/top.mag" }))?;
        assert_eq!(report.get("status"), Some(&json!("mismatch")), "{report}");
        assert_eq!(
            report.pointer("/differences/0/instance"),
            Some(&json!("R1"))
        );
        assert_eq!(s.history().len(), history);

        // A symbol nobody can find means the two circuits were not compared completely.
        s.execute(
            "sch.instance.place",
            &json!({ "symbol": "ghost.sym", "pos": [200, 0], "props": { "name": "x9" } }),
        )?;
        let report = s.execute("verify.lvs.run", &json!({ "layout": "/d/top.mag" }))?;
        assert!(report.to_string().contains("ghost.sym"), "{report}");
        Ok(())
    }

    #[test]
    fn extraction_runs_the_testbench_with_and_without_the_wires() -> Result<(), EngineError> {
        let mut s = Session::new();
        s.set_tool_host(Some(Arc::new(FakeTools)));
        let extracted = s.execute("verify.pex.extract", &json!({ "layout": "/d/top.mag" }))?;
        assert_eq!(extracted.get("complete"), Some(&json!(true)), "{extracted}");
        assert!(
            s.layout_netlist()
                .is_some_and(|n| n.contains("R0 a b rpoly"))
        );

        let deck = "* tb\n.subckt top b a\nR1 a b 1k\n.ends\nV1 in 0 1\nX1 0 in top\n.op\n.end\n";
        let params = json!({ "layout": "/d/top.mag", "deck": deck });
        assert!(
            s.execute("verify.pex.simulate", &params).is_err(),
            "no simulator"
        );
        s.set_sim_backend(Some(Box::new(MockSimBackend {
            raw: sample_ascii_multiplot().into_bytes(),
        })));
        let report = s.execute("verify.pex.simulate", &params)?;
        assert_eq!(report.pointer("/runs/1/run"), Some(&json!("layout")));
        let labels: Vec<_> = s
            .sim_dataset()
            .map(|d| d.plots.iter().map(|p| p.corner.clone()).collect())
            .unwrap_or_default();
        assert_eq!(labels.len(), 4);
        assert!(labels.contains(&Some("schematic".to_owned())), "{labels:?}");

        // A testbench that never uses the cell would give two equal results.
        let other = json!({ "layout": "/d/top.mag", "deck": "* tb\nV1 in 0 1\n.op\n.end\n" });
        assert!(s.execute("verify.pex.simulate", &other).is_err());
        Ok(())
    }
}
