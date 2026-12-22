// SPDX-License-Identifier: GPL-3.0-or-later
//! Physical verification commands (`verify.*`).

use std::collections::BTreeMap;
use std::sync::Arc;

use ferrolayout::{Marker, MarkerShape, Transform};
use ferroschem_verify::{
    DEFAULT_TIMEOUT_MS, DrcOptions, DrcReport, LayoutSource, MAX_TIMEOUT_MS, OpenedLayout, Pdk,
    PdkChoice, ToolHost,
};
use serde_json::{Value, json};

use crate::check_run::{CheckKind, Checked, VerifyRun};
use crate::layout::{edit::ToCheck, optional_str};
use crate::registry::CommandMeta;
use crate::{EngineError, Session, parse_f64_param, parse_u32_param};

/// Violations listed in a result unless `max_markers` says otherwise. Counts are always complete.
const DEFAULT_LISTED: u32 = 200;

/// Parameters every `verify.*` command takes.
fn common_properties() -> serde_json::Map<String, Value> {
    let Value::Object(map) = json!({
        "layout": { "type": "string", "description": "A .gds or .mag file; the loaded layout by default" },
        "cell": { "type": "string", "description": "Cell to check; the top cell by default" },
        "pdk": { "type": "string", "description": "PDK name such as sky130A; by default the project's, $PDK or the installed one the layout is drawn for" },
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

/// How many violations to list.
pub(crate) fn listed(params: &Value) -> Result<u32, EngineError> {
    parse_u32_param(params, "max_markers", DEFAULT_LISTED)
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
    /// Which open layout it is ([`ferrolayout_engine::Editor::id`]): another one may be open by the
    /// time a check ends.
    pub open: Option<u64>,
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
            "verify.drc.klayout" | "verify.drc.magic" | "verify.lvs.run" | "verify.pex.extract" => {
                self.verify_in_steps(id, params)
            }
            "verify.pex.simulate" => self.cmd_verify_pex_simulate(params),
            "verify.pex.decks" => self.cmd_verify_pex_decks(params),
            other => Err(EngineError::UnknownCommand(other.to_owned())),
        }
    }

    /// The PDK `params` ask for, with the project's as the usual one.
    pub(crate) fn pdk_choice<'a>(
        &'a self,
        params: &'a Value,
    ) -> Result<PdkChoice<'a>, EngineError> {
        Ok(PdkChoice {
            name: optional_str(params, "pdk")?,
            project: self.script_runtime.config.pdk.name.as_deref(),
            root: optional_str(params, "pdk_root")?,
        })
    }

    /// Read the shared parameters and make sure the layout is loaded.
    pub(crate) fn verify_job(&mut self, params: &Value) -> Result<Job, EngineError> {
        let opened = self.layout_to_check(params)?;
        self.verify_opened(params, opened, None)
    }

    /// [`Self::verify_job`] with the layout already read. Without a `cell`, a cell named
    /// `preferred` is taken before the top cell.
    pub(crate) fn verify_opened(
        &mut self,
        params: &Value,
        to_check: ToCheck,
        preferred: Option<&str>,
    ) -> Result<Job, EngineError> {
        let host = self.require_tool_host()?;
        let OpenedLayout {
            source,
            layout,
            pdk,
        } = to_check.opened;
        let seconds = parse_f64_param(params, "timeout_s", ms_to_s(DEFAULT_TIMEOUT_MS))?;
        if !(1.0..=ms_to_s(MAX_TIMEOUT_MS)).contains(&seconds) {
            return Err(invalid(format!(
                "`timeout_s` must be between 1 and {}",
                MAX_TIMEOUT_MS / 1000
            )));
        }
        let cell = optional_str(params, "cell")?;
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
                (to_check.is_open || l.path.as_deref() == Some(&source.path)).then(|| l.top.clone())
            })
            .filter(|c| cell.is_some() || layout.cell(c).is_some());
        let suits = ferrolayout::TechMap::new(&layout, &[]).suits_pdk(&pdk.name);
        let styles = pdk
            .layer_properties
            .as_deref()
            .filter(|_| suits)
            .and_then(|f| host.read_file(f, 16 * 1024 * 1024).ok())
            .and_then(|b| ferrolayout::parse_lyp(&String::from_utf8_lossy(&b)).ok())
            .unwrap_or_default();
        let open = self.layout.as_mut().filter(|_| to_check.is_open);
        let cell = match (open, kept) {
            (Some(open), Some(kept)) => {
                if open.layout().cell(&kept).is_none() {
                    return Err(invalid(format!("no cell `{kept}` in the layout")));
                }
                if open.styles.is_empty() {
                    open.styles = Arc::new(styles);
                }
                if open.top != kept {
                    open.top = kept;
                    open.markers.clear();
                    open.marker_rows.clear();
                }
                self.layout_changed = true;
                open.top.clone()
            }
            (_, kept) => {
                self.keep_unsaved_layout(params)?;
                self.install_layout(layout, styles, Some(source.path.clone()), kept.as_deref())?;
                let open = self.loaded_layout();
                open.map(|l| l.top.clone()).unwrap_or_default()
            }
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked above
        let timeout_ms = (seconds * 1000.0) as u64;
        Ok(Job {
            host,
            pdk,
            source,
            cell,
            timeout_ms,
            open: self.loaded_layout().map(|l| l.editor.id()),
        })
    }

    pub(crate) fn prepare_drc(
        &mut self,
        params: &Value,
        klayout: bool,
    ) -> Result<VerifyRun, EngineError> {
        let listed = listed(params)?;
        let deck_options = deck_options(params)?;
        let deck = optional_str(params, "deck")?.map(str::to_owned);
        let job = self.verify_job(params)?;
        let options = DrcOptions {
            timeout_ms: job.timeout_ms,
            deck_options,
            deck,
            own_items: self
                .loaded_layout()
                .and_then(|l| l.layout().cell(&job.cell))
                .map_or(0, |c| c.shapes.len() + c.refs.len()),
        };
        Ok(VerifyRun {
            command: if klayout {
                "verify.drc.klayout"
            } else {
                "verify.drc.magic"
            },
            job,
            kind: CheckKind::Drc {
                klayout,
                options,
                listed,
            },
        })
    }

    pub(crate) fn finish_drc(
        &mut self,
        checked: &Checked,
        report: DrcReport,
        listed: u32,
    ) -> Result<Value, EngineError> {
        let places = self.show_markers(checked.open, &report.markers);
        // Each listed violation also says where it is in the checked cell, for a viewer to go to.
        let first: Vec<Value> = report
            .markers
            .iter()
            .filter(|m| !m.waived)
            .take(listed as usize)
            .enumerate()
            .map(|(i, m)| {
                let mut v = json!(m);
                if let (Some(obj), Some(Some(at))) = (v.as_object_mut(), places.get(i)) {
                    obj.insert("at_um".to_owned(), json!(at));
                }
                v
            })
            .collect();
        let mut out = serde_json::to_value(&report).map_err(|e| invalid(e.to_string()))?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("pdk".to_owned(), json!(checked.pdk));
            obj.insert("layout".to_owned(), json!(checked.layout));
            obj.insert("markers".to_owned(), json!(first));
            obj.insert(
                "layout_warnings".to_owned(),
                json!(self.loaded_layout().map(|l| &l.layout().warnings)),
            );
            obj.insert("log_tail".to_owned(), json!(tail(&report.log)));
        }
        self.verify_log = Some(report.log);
        Ok(out)
    }

    /// Keep DRC results for `layout.render`, moved from micrometres in their own cells to database
    /// units of the top cell. Gives, for each violation that is not waived, its box in micrometres of
    /// the top cell, or `None` when its cell is not placed there.
    fn show_markers(&mut self, layout: Option<u64>, markers: &[Marker]) -> Vec<Option<[f64; 4]>> {
        // Another layout may have been loaded while the tool ran.
        let Some(l) = self
            .layout
            .as_mut()
            .filter(|l| layout == Some(l.editor.id()))
        else {
            return Vec::new();
        };
        let dbu = l.layout().dbu_um;
        let um = 1.0 / dbu;
        let mut places: BTreeMap<String, Option<Transform>> = BTreeMap::new();
        let mut out = Vec::new();
        let mut rows = Vec::new();
        let mut boxes = Vec::new();
        for (row, m) in markers.iter().filter(|m| !m.waived).enumerate() {
            // KLayout adds `:1` and so on when a cell breaks different rules in different places.
            let cell = m.cell.split(':').next().unwrap_or(&m.cell);
            let at = places
                .entry(cell.to_owned())
                .or_insert_with(|| l.hierarchy().first_placement(l.layout(), &l.top, cell));
            let Some(at) = at else {
                boxes.push(None);
                continue;
            };
            let map = |(x, y): (f64, f64)| at.apply(x * um, y * um);
            let placed: Vec<MarkerShape> = m
                .shapes
                .iter()
                .filter_map(|s| match s {
                    MarkerShape::Polygon(p) => {
                        Some(MarkerShape::Polygon(p.iter().copied().map(map).collect()))
                    }
                    MarkerShape::Edges(e) => Some(MarkerShape::Edges(
                        e.iter().map(|[a, b]| [map(*a), map(*b)]).collect(),
                    )),
                    MarkerShape::Note(_) => None,
                })
                .collect();
            let mut bbox: Option<[f64; 4]> = None;
            let mut grow = |(x, y): (f64, f64)| {
                let (x, y) = (x * dbu, y * dbu);
                bbox = Some(bbox.map_or([x, y, x, y], |b| {
                    [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)]
                }));
            };
            for s in &placed {
                match s {
                    MarkerShape::Polygon(p) => p.iter().copied().for_each(&mut grow),
                    MarkerShape::Edges(e) => e.iter().flatten().copied().for_each(&mut grow),
                    MarkerShape::Note(_) => {}
                }
            }
            boxes.push(bbox.filter(|b| b.iter().all(|v| v.is_finite())));
            rows.resize(rows.len() + placed.len(), row);
            out.extend(placed);
        }
        l.markers = out;
        l.marker_rows = rows;
        self.layout_changed = true;
        self.bump_revision();
        boxes
    }
}

pub(crate) fn deck_options(params: &Value) -> Result<BTreeMap<String, String>, EngineError> {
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
pub(crate) mod tests;
