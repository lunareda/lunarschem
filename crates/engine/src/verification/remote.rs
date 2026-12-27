// SPDX-License-Identifier: GPL-3.0-or-later
//! A layout check whose tools run on another computer, as the browser app's do.
//!
//! A browser cannot start Magic, KLayout or Netgen, and it holds the layout as data without a path.
//! So the three steps of [`crate::check_run`] are split between two sessions:
//! 1. [`Session::verify_prepare_remote`] puts the layout, the schematic's netlist and the settings
//!    into one message.
//! 2. [`answer_remote_check`], on the computer with the tools, runs the same check as the desktop app
//!    and writes the report as one message.
//! 3. [`RemoteRun::answered`] reads it, and [`Session::verify_finish`] keeps the results as always.
//!
//! The message may come from anywhere, so nothing in it can name a file on the computer with the
//! tools: file parameters are refused and `.include` lines are left out of the netlist.

use std::sync::Arc;

use lunarlayout::{Marker, MarkerShape};
use lunarlayout_verify::{PdkChoice, ToolHost, VerifyError, lvs::circuit_for, open_layout};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::check_run::{Checked, Outcome, VerifyDone};
use crate::layout::{LayoutData, LoadedLayout, optional_str};
use crate::lvs::{SchematicSide, wants_lvs_form};
use crate::simulation::with_layouts::ExtractionKey;
use crate::verify::invalid;
use crate::{EngineError, STEPPED_CHECKS, Session, base64, parse_bool_param};

/// Largest layout sent to another computer.
pub const MAX_REMOTE_LAYOUT_BYTES: usize = 64 * 1024 * 1024;
/// Text of a log or a tool's own report that is sent back.
const MAX_REPLY_TEXT: usize = 4 * 1024 * 1024;

/// Settings that are passed on. Every other one names a file, or a program to run.
const PASSED_ON: [&str; 9] = [
    "pdk",
    "timeout_s",
    "max_markers",
    "max_differences",
    "tool",
    "lvs_format",
    "black_boxes",
    "resistance",
    "check_connections",
];

/// The files [`answer_remote_check`] looks for in its folder.
const LAYOUT_FILE: &str = "layout.gds";
const NETLIST_FILE: &str = "schematic.spice";

/// The schematic in both forms: which one a check needs depends on the PDK, which only the other
/// computer knows.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SentSchematic {
    lvs_form: String,
    simulation_form: String,
    cell: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Request {
    command: String,
    params: Map<String, Value>,
    layout_base64: String,
    #[serde(default)]
    schematic: Option<SentSchematic>,
}

/// Why a check gave no report. The kinds are those an app words differently.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Refusal {
    kind: String,
    message: String,
    #[serde(default)]
    seconds: u64,
    /// The PDKs to choose from.
    #[serde(default)]
    names: Vec<String>,
}

impl Refusal {
    fn of(error: &VerifyError) -> Self {
        let (kind, message, seconds) = match error {
            VerifyError::ToolMissing(m) => ("tool_missing", m.clone(), 0),
            VerifyError::Timeout { tool, seconds } => ("timeout", tool.clone(), *seconds),
            other => ("failed", other.to_string(), 0),
        };
        Self {
            kind: kind.to_owned(),
            message,
            seconds,
            names: match error {
                VerifyError::WhichPdk(names) => names.clone(),
                _ => Vec::new(),
            },
        }
    }

    fn into_error(self) -> VerifyError {
        match self.kind.as_str() {
            "tool_missing" => VerifyError::ToolMissing(self.message),
            "timeout" => VerifyError::Timeout {
                tool: self.message,
                seconds: self.seconds,
            },
            _ if !self.names.is_empty() => VerifyError::WhichPdk(self.names),
            _ => VerifyError::Failed(self.message),
        }
    }
}

/// A DRC marker as it is sent.
#[derive(Debug, Serialize, Deserialize)]
struct SentMarker {
    rule: String,
    cell: String,
    waived: bool,
    #[serde(default)]
    polygons: Vec<Vec<(f64, f64)>>,
    #[serde(default)]
    edges: Vec<Vec<[(f64, f64); 2]>>,
}

impl SentMarker {
    fn of(marker: &Marker) -> Self {
        let mut sent = Self {
            rule: marker.rule.clone(),
            cell: marker.cell.clone(),
            waived: marker.waived,
            polygons: Vec::new(),
            edges: Vec::new(),
        };
        for shape in &marker.shapes {
            match shape {
                MarkerShape::Polygon(p) => sent.polygons.push(p.clone()),
                MarkerShape::Edges(e) => sent.edges.push(e.clone()),
                MarkerShape::Note(_) => {}
            }
        }
        sent
    }

    fn into_marker(self) -> Marker {
        let polygons = self.polygons.into_iter().map(MarkerShape::Polygon);
        let edges = self.edges.into_iter().map(MarkerShape::Edges);
        Marker {
            rule: self.rule,
            cell: self.cell,
            waived: self.waived,
            shapes: polygons.chain(edges).collect(),
        }
    }
}

/// What the browser still knows about a check that is under way elsewhere.
enum Waiting {
    Drc {
        listed: u32,
    },
    Lvs {
        schematic: SchematicSide,
        listed: u32,
    },
    Pex,
}

/// A check that is ready to be sent.
pub struct RemoteRun {
    command: &'static str,
    cell: String,
    checked: Checked,
    waiting: Waiting,
    request: String,
}

impl std::fmt::Debug for RemoteRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteRun")
            .field("command", &self.command)
            .field("cell", &self.cell)
            .finish_non_exhaustive()
    }
}

impl RemoteRun {
    /// The cell being checked.
    #[must_use]
    pub fn cell(&self) -> &str {
        &self.cell
    }

    /// The message for [`answer_remote_check`], once.
    #[must_use]
    pub fn take_request(&mut self) -> String {
        std::mem::take(&mut self.request)
    }

    /// Read the answer, or say why none came (`Err`).
    #[must_use]
    pub fn answered(mut self, reply: Result<&str, String>) -> VerifyDone {
        let reply = reply.map_err(VerifyError::Failed).and_then(read_reply);
        if let Ok(reply) = &reply {
            reply
                .get("pdk")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .clone_into(&mut self.checked.pdk);
        }
        let outcome = match self.waiting {
            Waiting::Drc { listed } => Outcome::Drc {
                report: reply.and_then(|mut r| {
                    let markers: Vec<SentMarker> = part(&mut r, "markers")?;
                    let mut report: lunarlayout_verify::DrcReport = part(&mut r, "report")?;
                    report.markers = markers.into_iter().map(SentMarker::into_marker).collect();
                    Ok(report)
                }),
                listed,
            },
            Waiting::Lvs { schematic, listed } => Outcome::Lvs {
                report: reply.and_then(|mut r| part(&mut r, "report")),
                schematic,
                from_document: true,
                listed,
            },
            Waiting::Pex => Outcome::Pex {
                report: reply.and_then(|mut r| part(&mut r, "report")),
            },
        };
        VerifyDone {
            command: self.command,
            checked: self.checked,
            outcome,
        }
    }
}

fn unreadable(e: &serde_json::Error) -> VerifyError {
    VerifyError::Failed(format!("the answer to the check cannot be read: {e}"))
}

fn read_reply(text: &str) -> Result<Value, VerifyError> {
    let mut reply: Value = serde_json::from_str(text).map_err(|e| unreadable(&e))?;
    if let Some(refusal) = reply.get_mut("refused").map(Value::take) {
        let refusal: Refusal = serde_json::from_value(refusal).map_err(|e| unreadable(&e))?;
        return Err(refusal.into_error());
    }
    Ok(reply)
}

fn part<T: serde::de::DeserializeOwned>(reply: &mut Value, key: &str) -> Result<T, VerifyError> {
    let value = reply.get_mut(key).map(Value::take).unwrap_or_default();
    serde_json::from_value(value).map_err(|e| unreadable(&e))
}

/// What is sent with the layout.
struct RemoteWork {
    command: &'static str,
    waiting: Waiting,
    schematic: Option<SentSchematic>,
    extraction: Option<ExtractionKey>,
}

/// The extraction of `cell` for a run, by the programs of another computer.
pub(crate) fn remote_extraction(
    params: &Value,
    loaded: &LoadedLayout,
    cell: String,
    key: ExtractionKey,
) -> Result<RemoteRun, EngineError> {
    let work = RemoteWork {
        command: "verify.pex.extract",
        waiting: Waiting::Pex,
        schematic: None,
        extraction: Some(key),
    };
    send(params, loaded, cell, work)
}

fn send(
    params: &Value,
    loaded: &LoadedLayout,
    cell: String,
    work: RemoteWork,
) -> Result<RemoteRun, EngineError> {
    // As it is on screen, which is the file itself until something is changed.
    if loaded.layout().outlines_only {
        return Err(invalid(
            "LEF and DEF show cells from the outside only: check the GDSII file of the block",
        ));
    }
    let written;
    let unchanged = loaded.data.as_ref().filter(|_| !loaded.is_modified());
    let bytes = match unchanged.and_then(LayoutData::gds) {
        Some(gds) => gds,
        _ => {
            written = loaded.to_gds("", None)?.bytes;
            &written
        }
    };
    if bytes.starts_with(&[0x1f, 0x8b]) {
        return Err(invalid(
            "not supported yet: checks on a gzip-compressed layout; unpack it to .gds first",
        ));
    }
    if bytes.len() > MAX_REMOTE_LAYOUT_BYTES {
        return Err(EngineError::from(VerifyError::LimitExceeded(format!(
            "the layout is larger than the {} MB that can be sent; use the desktop app",
            MAX_REMOTE_LAYOUT_BYTES / 1024 / 1024
        ))));
    }
    let mut sent: Map<String, Value> = PASSED_ON
        .iter()
        .filter_map(|k| Some(((*k).to_owned(), params.get(*k)?.clone())))
        .collect();
    sent.insert("cell".to_owned(), json!(cell));
    let checked = Checked {
        pdk: String::new(),
        layout: loaded.layout().name.clone(),
        open: Some(loaded.editor.id()),
        extraction: work.extraction,
    };
    let request = serde_json::to_string(&Request {
        command: work.command.to_owned(),
        params: sent,
        layout_base64: base64::encode(bytes),
        schematic: work.schematic,
    })
    .map_err(|e| invalid(e.to_string()))?;
    Ok(RemoteRun {
        command: work.command,
        cell,
        checked,
        waiting: work.waiting,
        request,
    })
}

impl Session {
    /// Step 1 for tools on another computer: one of [`STEPPED_CHECKS`] on the loaded layout.
    ///
    /// # Errors
    /// Wrong parameters, no layout loaded as data, or one that is too large to send.
    pub fn verify_prepare_remote(
        &mut self,
        id: &str,
        params: &Value,
    ) -> Result<RemoteRun, EngineError> {
        let command = STEPPED_CHECKS
            .into_iter()
            .find(|c| *c == id)
            .ok_or_else(|| EngineError::UnknownCommand(id.to_owned()))?;
        let (waiting, schematic) = match command {
            "verify.lvs.run" => {
                let (schematic, sent) = self.sent_schematic(params)?;
                let listed = crate::lvs::listed(params)?;
                (Waiting::Lvs { schematic, listed }, Some(sent))
            }
            "verify.pex.extract" => (Waiting::Pex, None),
            _ => {
                let listed = crate::verify::listed(params)?;
                (Waiting::Drc { listed }, None)
            }
        };
        let loaded = self
            .loaded_layout()
            .ok_or_else(|| invalid("no layout: open one first"))?;
        let cell = match optional_str(params, "cell")? {
            Some(cell) => cell.to_owned(),
            // For LVS the cell named like the schematic comes before the top cell.
            None => schematic
                .as_ref()
                .and_then(|s| {
                    let mut cells = loaded.layout().cells.iter();
                    cells.find(|c| c.name.eq_ignore_ascii_case(&s.cell))
                })
                .map_or_else(|| loaded.top.clone(), |c| c.name.clone()),
        };
        let extraction = match command {
            "verify.pex.extract" => {
                let resistance = parse_bool_param(params, "resistance", false)?;
                self.extraction_key(params, &cell, resistance)?
            }
            _ => None,
        };
        let work = RemoteWork {
            command,
            waiting,
            schematic,
            extraction,
        };
        send(params, loaded, cell, work)
    }

    fn sent_schematic(
        &mut self,
        params: &Value,
    ) -> Result<(SchematicSide, SentSchematic), EngineError> {
        let simulation = self.document_side(None, false)?;
        let mut lvs = self.document_side(None, true)?;
        // As on this computer: of a testbench, the circuit of the layout's cell is compared.
        let top = self.loaded_layout().map(|l| l.top.clone());
        let asked = optional_str(params, "cell")?.or(top.as_deref());
        let named = optional_str(params, "schematic_cell")?.map(str::to_owned);
        if let Some(cell) = named.or_else(|| circuit_for(&lvs.spice, asked)) {
            lvs.cell = cell;
        }
        let sent = SentSchematic {
            lvs_form: lvs.spice.clone(),
            simulation_form: simulation.spice,
            cell: lvs.cell.clone(),
        };
        Ok((lvs, sent))
    }
}

/// Step 2: run the check in `request` through `host` and give the answer as JSON text.
///
/// `store` puts a file into an empty folder of this check and gives its path. A check that cannot
/// run is an answer too.
pub fn answer_remote_check(
    host: Arc<dyn ToolHost>,
    request: &[u8],
    pdk_root: Option<&str>,
    store: &dyn Fn(&str, &[u8]) -> std::io::Result<String>,
) -> String {
    let reply = match answer(host, request, pdk_root, store) {
        Ok(reply) => reply,
        Err(e) => {
            let refusal = match &e {
                EngineError::Verify(v) => Refusal::of(v),
                other => Refusal::of(&VerifyError::Failed(other.to_string())),
            };
            json!({ "refused": refusal })
        }
    };
    reply.to_string()
}

fn answer(
    host: Arc<dyn ToolHost>,
    request: &[u8],
    pdk_root: Option<&str>,
    store: &dyn Fn(&str, &[u8]) -> std::io::Result<String>,
) -> Result<Value, EngineError> {
    let request: Request = serde_json::from_slice(request)
        .map_err(|e| invalid(format!("the check cannot be read: {e}")))?;
    let mut params: Map<String, Value> = request
        .params
        .into_iter()
        .filter(|(k, _)| k == "cell" || PASSED_ON.contains(&k.as_str()))
        .collect();
    let layout = base64::decode(&request.layout_base64).map_err(invalid)?;
    if layout.len() > MAX_REMOTE_LAYOUT_BYTES {
        return Err(VerifyError::LimitExceeded("the layout is too large".to_owned()).into());
    }
    let keep = |name: &str, bytes: &[u8]| {
        store(name, bytes).map_err(|e| {
            EngineError::from(VerifyError::Failed(format!(
                "cannot write `{name}` for the check: {e}"
            )))
        })
    };
    if let Some(root) = pdk_root {
        params.insert("pdk_root".to_owned(), json!(root));
    }
    let path = keep(LAYOUT_FILE, layout.as_slice())?;
    drop(layout);
    let mut left_out = 0;
    if request.command == "verify.lvs.run" {
        let schematic = request
            .schematic
            .ok_or_else(|| invalid("the check has no schematic"))?;
        let name = params.get("pdk").and_then(Value::as_str);
        let choice = PdkChoice {
            name,
            project: None,
            root: pdk_root,
        };
        let pdk = open_layout(host.as_ref(), &path, choice)?.pdk;
        let klayout = params.get("tool").and_then(Value::as_str) == Some("klayout");
        let form = if wants_lvs_form(&Value::Object(params.clone()), &pdk.name, klayout)? {
            schematic.lvs_form
        } else {
            schematic.simulation_form
        };
        let (spice, count) = without_includes(&form);
        left_out = count;
        let path = keep(NETLIST_FILE, spice.as_bytes())?;
        params.insert("schematic_netlist".to_owned(), json!(path));
        params.insert("schematic_cell".to_owned(), json!(schematic.cell));
    }
    params.insert("layout".to_owned(), json!(path));

    let mut session = Session::new();
    session.set_tool_host(Some(host));
    let run = session.verify_prepare(&request.command, &Value::Object(params))?;
    drop(session);
    let done = run.run();
    let pdk = done.checked.pdk;
    let (report, markers) = match done.outcome {
        Outcome::Drc { report, .. } => {
            let r = report?;
            let markers: Vec<SentMarker> = r.markers.iter().map(SentMarker::of).collect();
            let report = with(&r, &[("log", shorten(&r.log))])?;
            (report, json!(markers))
        }
        Outcome::Lvs { report, .. } => {
            let mut r = report?;
            if left_out > 0 {
                r.notes.push(format!(
                    "{left_out} `.include` or `.lib` lines of the schematic were left out: they name \
                     files of another computer"
                ));
            }
            let report = with(
                &r,
                &[
                    ("log", shorten(&r.log)),
                    ("report", shorten(&r.report)),
                    ("layout_netlist", &r.layout_netlist),
                ],
            )?;
            (report, Value::Null)
        }
        Outcome::Pex { report } => {
            let r = report?;
            let report = with(&r, &[("log", shorten(&r.log)), ("netlist", &r.netlist)])?;
            (report, Value::Null)
        }
    };
    Ok(json!({ "pdk": pdk, "report": report, "markers": markers }))
}

/// `report` as JSON with the long texts that a command's result leaves out.
fn with(report: &impl Serialize, texts: &[(&str, &str)]) -> Result<Value, EngineError> {
    let mut value = serde_json::to_value(report).map_err(|e| invalid(e.to_string()))?;
    if let Some(obj) = value.as_object_mut() {
        for (key, text) in texts {
            obj.insert((*key).to_owned(), json!(text));
        }
    }
    Ok(value)
}

/// The end of a long text, which holds the result.
fn shorten(text: &str) -> &str {
    let mut from = text.len().saturating_sub(MAX_REPLY_TEXT);
    while !text.is_char_boundary(from) {
        from += 1;
    }
    text.get(from..).unwrap_or(text)
}

/// A netlist without the lines that make Netgen or KLayout read other files, and how many there were.
fn without_includes(spice: &str) -> (String, usize) {
    let mut out = String::with_capacity(spice.len());
    let mut count = 0;
    let mut inside = false;
    for line in spice.lines() {
        let start = line.trim_start().to_ascii_lowercase();
        if start.starts_with(".inc") || start.starts_with(".lib") {
            inside = true;
            count += 1;
            continue;
        }
        if inside && (start.starts_with('+') || start.is_empty() || start.starts_with('*')) {
            continue;
        }
        inside = false;
        out.push_str(line);
        out.push('\n');
    }
    (out, count)
}

#[cfg(test)]
pub(crate) mod tests;
