// SPDX-License-Identifier: GPL-3.0-or-later
//! What the Layout Checks panel holds: the settings of each check, the run under way, and
//! what the last DRC, LVS and extraction found.
//!
//! The results come from the engine as JSON (the same JSON an agent gets) and are read here into
//! small structs the panel can draw. Anything the JSON does not say plainly is treated as "did not
//! finish", never as clean or matching.

use lunarlayout_egui::DifferencePlace;
use serde::Deserialize as _;
use serde_json::{Map, Value, json};

/// The three checks, one page each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CheckPage {
    #[default]
    Drc,
    Lvs,
    Extraction,
}

impl CheckPage {
    pub const ALL: [Self; 3] = [Self::Drc, Self::Lvs, Self::Extraction];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Drc => "DRC",
            Self::Lvs => "LVS",
            Self::Extraction => "Extraction",
        }
    }

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Drc => "drc",
            Self::Lvs => "lvs",
            Self::Extraction => "pex",
        }
    }
}

/// Which program finds rule violations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DrcTool {
    #[default]
    Magic,
    Klayout,
}

/// Which programs compare layout and schematic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LvsTool {
    /// Magic finds the devices, Netgen compares.
    #[default]
    Netgen,
    /// The PDK's KLayout deck does both.
    Klayout,
}

/// The layout programs, as the panel names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutTool {
    Magic,
    Klayout,
    Netgen,
}

impl LayoutTool {
    pub const ALL: [Self; 3] = [Self::Magic, Self::Klayout, Self::Netgen];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Magic => "Magic",
            Self::Klayout => "KLayout",
            Self::Netgen => "Netgen",
        }
    }

    /// The key in [`lunarschem_toolpaths`] and Preferences > Tools.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Magic => "magic",
            Self::Klayout => "klayout",
            Self::Netgen => "netgen",
        }
    }

    /// The variable that names the program when it is not on `PATH`.
    #[must_use]
    pub const fn variable(self) -> &'static str {
        match self {
            Self::Magic => "MAGIC_BIN",
            Self::Klayout => "KLAYOUT_BIN",
            Self::Netgen => "NETGEN_BIN",
        }
    }
}

/// Where the last run stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CheckStatus {
    #[default]
    Idle,
    Running {
        run_id: u64,
        tab_id: u64,
        page: CheckPage,
        /// What is being checked, for the status line.
        what: String,
    },
    /// The run could not start or did not end with a report.
    Failed {
        page: CheckPage,
        failure: CheckFailure,
    },
    Stopped {
        page: CheckPage,
    },
}

/// Why a run gave no report. Each kind gets its own words in the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckFailure {
    /// A program is not installed or cannot be found.
    ToolMissing(String),
    /// The run was ended at its time limit.
    Timeout(String),
    /// More than one PDK suits the layout; the panel offers these.
    WhichPdk(Vec<String>),
    /// Anything else: no PDK, a layout that cannot be read, a wrong setting.
    Other(String),
}

impl CheckFailure {
    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::ToolMissing(m) | Self::Timeout(m) | Self::Other(m) => m,
            Self::WhichPdk(_) => "more than one suits the layout. Choose the one it is drawn for:",
        }
    }
}

/// One rule that was broken.
#[derive(Debug, Clone, PartialEq)]
pub struct DrcRuleRow {
    pub rule: String,
    pub description: String,
    pub count: usize,
}

/// One listed violation.
#[derive(Debug, Clone, PartialEq)]
pub struct DrcMarkerRow {
    pub rule: String,
    pub cell: String,
    /// Where it is in the checked cell, in micrometres: `[x0, y0, x1, y1]`.
    pub at_um: Option<[f64; 4]>,
}

/// The outcome of a check, as the engine reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Clean or matching: every part was checked and nothing was found.
    Pass,
    /// Violations or differences were found.
    Fail,
    /// Something was not checked, so nothing can be said.
    Incomplete,
}

impl Verdict {
    /// Read a status word. Anything unknown is incomplete.
    #[must_use]
    pub fn from_status(status: Option<&str>) -> Self {
        match status {
            Some("clean" | "match") => Self::Pass,
            Some("violations" | "mismatch") => Self::Fail,
            _ => Self::Incomplete,
        }
    }
}

/// What the last DRC found.
#[derive(Debug, Clone, PartialEq)]
pub struct DrcResult {
    pub verdict: Verdict,
    pub tool: String,
    pub cell: String,
    pub pdk: String,
    pub layout: String,
    pub violations: usize,
    pub waived: usize,
    pub rules_checked: Option<usize>,
    pub rules: Vec<DrcRuleRow>,
    pub markers: Vec<DrcMarkerRow>,
    pub problems: Vec<String>,
    pub notes: Vec<String>,
    pub duration_ms: u64,
    /// The open layout and the step of its history that was checked.
    pub checked: Option<(u64, u64)>,
}

/// What kind of thing differs between layout and schematic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DifferenceKind {
    Net,
    Device,
    Property,
    Pin,
}

impl DifferenceKind {
    fn parse(word: Option<&str>) -> Self {
        match word {
            Some("device") => Self::Device,
            Some("property") => Self::Property,
            Some("pin") => Self::Pin,
            _ => Self::Net,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Net => "Net",
            Self::Device => "Device",
            Self::Property => "Size",
            Self::Pin => "Pin",
        }
    }
}

/// One difference between layout and schematic.
#[derive(Debug, Clone, PartialEq)]
pub struct LvsDifferenceRow {
    pub kind: DifferenceKind,
    pub cell: String,
    pub layout: Option<String>,
    pub schematic: Option<String>,
    pub detail: String,
    /// The schematic instance it names, when the open schematic has it.
    pub instance: Option<String>,
    /// The schematic net it names, when the open schematic has it.
    pub net: Option<String>,
    /// Where it is in the layout; without outlines when that is not known.
    pub place: DifferencePlace,
}

impl LvsDifferenceRow {
    /// Whether there is something to show on that side.
    #[must_use]
    pub const fn is_on(&self, side: ShowOn) -> bool {
        match side {
            ShowOn::Layout => !self.place.outlines.is_empty(),
            ShowOn::Schematic => self.instance.is_some() || self.net.is_some(),
        }
    }
}

/// Where a difference is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowOn {
    Layout,
    Schematic,
}

/// Counts on both sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sides {
    pub layout: u64,
    pub schematic: u64,
}

/// What the last LVS found.
#[derive(Debug, Clone, PartialEq)]
pub struct LvsResult {
    pub verdict: Verdict,
    pub tool: String,
    pub layout_cell: String,
    pub schematic_cell: String,
    pub pdk: String,
    pub layout: String,
    /// The tool's own words.
    pub result: String,
    pub devices: Sides,
    pub nets: Sides,
    pub difference_count: usize,
    pub differences: Vec<LvsDifferenceRow>,
    pub problems: Vec<String>,
    pub notes: Vec<String>,
    pub duration_ms: u64,
    /// The tab whose schematic was compared, for selecting what a difference names.
    pub tab_id: u64,
    /// The sheet that was compared, as the session writes it (`""` for the top sheet).
    pub sheet: String,
    /// The difference last shown on the schematic.
    pub shown: Option<usize>,
    /// The open layout and the step of its history that was compared.
    pub checked: Option<(u64, u64)>,
}

/// What the last extraction found.
#[derive(Debug, Clone, PartialEq)]
pub struct PexResult {
    pub complete: bool,
    pub cell: String,
    pub pdk: String,
    pub layout: String,
    pub ports: Vec<String>,
    pub devices: usize,
    pub capacitors: usize,
    pub resistors: usize,
    pub total_capacitance_ff: f64,
    pub problems: Vec<String>,
    pub notes: Vec<String>,
    pub netlist: String,
    pub resistance: bool,
    /// The open layout and the step of its history that was extracted.
    pub checked: Option<(u64, u64)>,
}

/// The Layout Checks panel.
#[derive(Debug, Clone)]
pub struct LayoutChecksState {
    pub page: CheckPage,
    /// A `.gds` or `.mag` file; empty means the layout already loaded.
    pub layout_path: String,
    /// The path was edited in the panel and its file is not open yet.
    pub(crate) typed: bool,
    /// The cell to check; empty means the top cell, or the schematic's for LVS.
    pub cell: String,
    /// A PDK name such as `sky130A`; empty means the one the layout is drawn for.
    pub pdk: String,
    /// The folder of the PDKs; empty means `$PDK_ROOT`.
    pub pdk_root: String,
    pub drc_tool: DrcTool,
    pub lvs_tool: LvsTool,
    /// Extract wire resistance as well as capacitance.
    pub resistance: bool,
    /// Read a GDSII layout a second time to check its connections.
    pub check_connections: bool,
    /// Stop a tool after this many minutes.
    pub timeout_min: u32,
    /// The app can start the layout programs, itself or through the Local Bridge.
    pub runs_available: bool,
    /// The programs are on the Local Bridge's computer (the browser app).
    pub on_bridge: bool,
    /// Which programs were found, when the app looked: `(tool, path)`.
    pub tools_found: Option<Vec<(LayoutTool, Option<String>)>>,
    pub status: CheckStatus,
    pub drc: Option<DrcResult>,
    pub lvs: Option<LvsResult>,
    pub pex: Option<PexResult>,
    /// The extraction itself, for the testbench that simulates with it.
    pub(crate) pex_report: Option<lunarlayout_verify::PexReport>,
    /// The tool's complete log of the last run.
    pub log: String,
    pub show_log: bool,
    pub next_run_id: u64,
    /// The sheet shown when the LVS under way started.
    pub lvs_sheet: String,
    /// The open layout and the step of its history when the check under way started.
    pub(crate) started_on: Option<(u64, u64)>,
    /// A box in the checked cell, in micrometres, for the Layout panel to zoom to, and the marker
    /// there for it to stand on.
    pub focus: Option<([f64; 4], Option<usize>)>,
    /// The Layout panel's view.
    pub view: lunarlayout_egui::LayoutViewState,
    /// The schematic that goes with the layout, for finding parts of one in the other.
    pub(crate) schematic: super::cross_probe::SchematicBeside,
    /// The Layout panel lists the layers beside the view.
    pub show_layers: bool,
    /// The Layout panel has the drawing tools out. Off, it is a viewer in which nothing can be
    /// moved by accident.
    pub editing: bool,
}

impl Default for LayoutChecksState {
    fn default() -> Self {
        Self {
            page: CheckPage::Drc,
            layout_path: String::new(),
            typed: false,
            cell: String::new(),
            pdk: String::new(),
            pdk_root: String::new(),
            drc_tool: DrcTool::Magic,
            lvs_tool: LvsTool::Netgen,
            resistance: false,
            check_connections: true,
            timeout_min: 10,
            runs_available: false,
            on_bridge: false,
            tools_found: None,
            status: CheckStatus::Idle,
            drc: None,
            lvs: None,
            pex: None,
            pex_report: None,
            log: String::new(),
            show_log: false,
            next_run_id: 0,
            lvs_sheet: String::new(),
            started_on: None,
            focus: None,
            view: lunarlayout_egui::LayoutViewState::new(),
            schematic: super::cross_probe::SchematicBeside::default(),
            show_layers: false,
            editing: false,
        }
    }
}

/// What a page needs besides the shared settings.
fn page_tools(page: CheckPage, drc: DrcTool, lvs: LvsTool) -> &'static [LayoutTool] {
    match (page, drc, lvs) {
        (CheckPage::Drc, DrcTool::Magic, _) | (CheckPage::Extraction, _, _) => &[LayoutTool::Magic],
        (CheckPage::Drc, DrcTool::Klayout, _) | (CheckPage::Lvs, _, LvsTool::Klayout) => {
            &[LayoutTool::Klayout]
        }
        (CheckPage::Lvs, _, LvsTool::Netgen) => &[LayoutTool::Magic, LayoutTool::Netgen],
    }
}

impl LayoutChecksState {
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self.status, CheckStatus::Running { .. })
    }

    /// Drop what was found in another layout: next to the new one it would read as its own.
    pub fn forget_results(&mut self) {
        self.drc = None;
        self.lvs = None;
        self.pex = None;
        self.pex_report = None;
        self.log.clear();
        self.view.differences.set(Vec::new());
        if !self.is_running() {
            self.status = CheckStatus::Idle;
        }
    }

    /// The engine command for `page` with the chosen tools.
    #[must_use]
    pub const fn command(&self, page: CheckPage) -> &'static str {
        match (page, self.drc_tool) {
            (CheckPage::Drc, DrcTool::Magic) => "verify.drc.magic",
            (CheckPage::Drc, DrcTool::Klayout) => "verify.drc.klayout",
            (CheckPage::Lvs, _) => "verify.lvs.run",
            (CheckPage::Extraction, _) => "verify.pex.extract",
        }
    }

    /// The programs `page` needs that the app looked for and did not find.
    #[must_use]
    pub fn missing_tools(&self, page: CheckPage) -> Vec<LayoutTool> {
        let Some(found) = &self.tools_found else {
            return Vec::new();
        };
        page_tools(page, self.drc_tool, self.lvs_tool)
            .iter()
            .copied()
            .filter(|t| found.iter().any(|(f, path)| f == t && path.is_none()))
            .collect()
    }

    /// The command's parameters from the panel's settings. Empty fields are left out, so the
    /// engine's own defaults apply.
    #[must_use]
    pub fn params(&self, page: CheckPage) -> Value {
        let mut map = Map::new();
        let mut text = |key: &str, value: &str| {
            let value = value.trim();
            if !value.is_empty() {
                map.insert(key.to_owned(), json!(value));
            }
        };
        text("layout", &self.layout_path);
        text("cell", &self.cell);
        text("pdk", &self.pdk);
        text("pdk_root", &self.pdk_root);
        map.insert(
            "timeout_s".to_owned(),
            json!(f64::from(self.timeout_min.clamp(1, 360)) * 60.0),
        );
        match page {
            CheckPage::Drc => {
                map.insert("max_markers".to_owned(), json!(MAX_LISTED));
            }
            CheckPage::Lvs => {
                let tool = match self.lvs_tool {
                    LvsTool::Netgen => "netgen",
                    LvsTool::Klayout => "klayout",
                };
                map.insert("tool".to_owned(), json!(tool));
                map.insert("max_differences".to_owned(), json!(MAX_LISTED));
                map.insert(
                    "check_connections".to_owned(),
                    json!(self.check_connections),
                );
            }
            CheckPage::Extraction => {
                map.insert("resistance".to_owned(), json!(self.resistance));
                map.insert(
                    "check_connections".to_owned(),
                    json!(self.check_connections),
                );
            }
        }
        Value::Object(map)
    }

    /// The last result of `page`, as pass, fail or incomplete.
    #[must_use]
    pub fn verdict(&self, page: CheckPage) -> Option<Verdict> {
        match page {
            CheckPage::Drc => self.drc.as_ref().map(|r| r.verdict),
            CheckPage::Lvs => self.lvs.as_ref().map(|r| r.verdict),
            CheckPage::Extraction => self.pex.as_ref().map(|r| {
                if r.complete {
                    Verdict::Pass
                } else {
                    Verdict::Incomplete
                }
            }),
        }
    }
}

/// Most violations or differences listed in the panel. The counts are always complete.
pub const MAX_LISTED: u32 = 500;

fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn count(v: &Value, key: &str) -> usize {
    v.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0)
}

fn texts(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn sides(v: &Value, key: &str) -> Sides {
    let side = |k| v.get(key).and_then(|s| s.get(k)).and_then(Value::as_u64);
    Sides {
        layout: side("layout").unwrap_or(0),
        schematic: side("schematic").unwrap_or(0),
    }
}

fn tool_label(v: &Value) -> String {
    match v.get("tool").and_then(Value::as_str) {
        Some("magic") => "Magic".to_owned(),
        Some("klayout") => "KLayout".to_owned(),
        Some("netgen") => "Netgen".to_owned(),
        Some(other) => other.to_owned(),
        None => String::new(),
    }
}

/// The box of a listed violation, if the engine found where it is.
fn at_um(v: &Value) -> Option<[f64; 4]> {
    let a = v.get("at_um")?.as_array()?;
    let n = |i: usize| a.get(i).and_then(Value::as_f64).filter(|x| x.is_finite());
    Some([n(0)?, n(1)?, n(2)?, n(3)?])
}

/// Read the result of `verify.drc.*`.
#[must_use]
pub fn read_drc(v: &Value) -> DrcResult {
    let rules = v
        .get("rules")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|r| DrcRuleRow {
            rule: text(r, "rule"),
            description: text(r, "description"),
            count: count(r, "count"),
        })
        .collect();
    let markers = v
        .get("markers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|m| DrcMarkerRow {
            rule: text(m, "rule"),
            cell: text(m, "cell"),
            at_um: at_um(m),
        })
        .collect();
    let violations = count(v, "violations");
    let mut verdict = Verdict::from_status(v.get("status").and_then(Value::as_str));
    // A clean report that still counts violations is not clean.
    if verdict == Verdict::Pass && violations > 0 {
        verdict = Verdict::Incomplete;
    }
    DrcResult {
        verdict,
        tool: tool_label(v),
        cell: text(v, "cell"),
        pdk: text(v, "pdk"),
        layout: text(v, "layout"),
        violations,
        waived: count(v, "waived"),
        rules_checked: v
            .get("rules_checked")
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok()),
        rules,
        markers,
        problems: texts(v, "problems"),
        notes: texts(v, "notes"),
        duration_ms: v.get("duration_ms").and_then(Value::as_u64).unwrap_or(0),
        checked: None,
    }
}

/// Read the result of `verify.lvs.run`.
#[must_use]
pub fn read_lvs(v: &Value, tab_id: u64) -> LvsResult {
    let differences = v
        .get("differences")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|d| {
            let opt = |k: &str| d.get(k).and_then(Value::as_str).map(str::to_owned);
            LvsDifferenceRow {
                kind: DifferenceKind::parse(d.get("kind").and_then(Value::as_str)),
                cell: text(d, "cell"),
                layout: opt("layout"),
                schematic: opt("schematic"),
                detail: text(d, "detail"),
                instance: opt("instance"),
                net: opt("net"),
                place: DifferencePlace {
                    cell: text(d, "layout_cell"),
                    outlines: d
                        .get("outlines")
                        .and_then(|o| Vec::deserialize(o).ok())
                        .unwrap_or_default(),
                },
            }
        })
        .collect();
    let difference_count = count(v, "difference_count");
    let mut verdict = Verdict::from_status(v.get("status").and_then(Value::as_str));
    if verdict == Verdict::Pass && difference_count > 0 {
        verdict = Verdict::Incomplete;
    }
    LvsResult {
        verdict,
        tool: tool_label(v),
        layout_cell: text(v, "layout_cell"),
        schematic_cell: text(v, "schematic_cell"),
        pdk: text(v, "pdk"),
        layout: text(v, "layout"),
        result: text(v, "result"),
        devices: sides(v, "devices"),
        nets: sides(v, "nets"),
        difference_count,
        differences,
        problems: texts(v, "problems"),
        notes: texts(v, "notes"),
        duration_ms: v.get("duration_ms").and_then(Value::as_u64).unwrap_or(0),
        tab_id,
        sheet: String::new(),
        shown: None,
        checked: None,
    }
}

/// Read the result of `verify.pex.extract`.
#[must_use]
pub fn read_pex(v: &Value, resistance: bool) -> PexResult {
    let problems = texts(v, "problems");
    PexResult {
        // Only a report that says so itself, with nothing missing, is complete.
        complete: v.get("complete").and_then(Value::as_bool) == Some(true) && problems.is_empty(),
        cell: text(v, "cell"),
        pdk: text(v, "pdk"),
        layout: text(v, "layout"),
        ports: texts(v, "ports"),
        devices: count(v, "devices"),
        capacitors: count(v, "capacitors"),
        resistors: count(v, "resistors"),
        total_capacitance_ff: v
            .get("total_capacitance_ff")
            .and_then(Value::as_f64)
            .filter(|c| c.is_finite())
            .unwrap_or(0.0),
        problems,
        notes: texts(v, "notes"),
        netlist: text(v, "netlist"),
        resistance,
        checked: None,
    }
}
