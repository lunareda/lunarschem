// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools an agent sees: a small set for everyday work, and two that reach every other command.
//!
//! LunarSchem has hundreds of commands. Listing each as a tool fills an agent's context before it starts and
//! makes it pick the wrong one. So `tools/list` names the commands that most work needs, with a description
//! written for agents, and `find_commands` and `run_command` for the rest. The commands themselves are those of
//! the engine; nothing here changes what they do. A call to any command's own tool name still works.

use lunarschem_engine::{CommandMeta, command_catalog, is_assistant_allowed_command};
use serde_json::{Map, Value, json};

use super::protocol::command_id_to_tool_name;

pub const FIND_COMMANDS: &str = "find_commands";
pub const RUN_COMMAND: &str = "run_command";
pub const OPEN_FILE: &str = "open_file";
pub const SAVE_FILE: &str = "save_file";

/// Most commands that `find_commands` answers with their settings; the others are only named.
const MAX_DETAILED: usize = 6;
/// Most commands it names after those.
const MAX_NAMED: usize = 20;

/// A command listed as a tool of its own.
struct Listed {
    id: &'static str,
    /// It only looks, so that a client may run it without asking.
    reads: bool,
    description: &'static str,
}

const LISTED: &[Listed] = &[
    Listed {
        id: "lib.search",
        reads: true,
        description: "Find a part to place, in the built-in library, the PDK and the project. The `id` of a match is the `symbol` to place. Search one word, such as \"resistor\", \"nfet_01v8\" or \"vsource\".",
    },
    Listed {
        id: "doc.instances",
        reads: true,
        description: "List the parts on the open sheet: name, index, symbol, position, and each pin's name and place. Read it before wiring, to use the right pin names.",
    },
    Listed {
        id: "net.list",
        reads: true,
        description: "List the nets of the open sheet and what is shorted. Use it after wiring, to see that the circuit is what you meant.",
    },
    Listed {
        id: "edit.batch",
        reads: false,
        description: "Change the open schematic or symbol. The steps run in order as one undo step; when one fails, none is kept. The usual steps:\n\
- sch.instance.place {symbol, name, near: \"R1\" or pos: [x, y], rot: 0-3, props: {value: \"10k\"}}. Without `near` and `pos` the part goes into free space.\n\
- sch.wire.add {a: \"R1:P\", b: \"C1:p\", lab: \"out\"}. Give ends as instance:pin, never as guessed coordinates; the wire finds its own way. `lab` names the net.\n\
- sch.prop.set {target: {kind: \"instance\", name: \"R1\"}, key: \"value\", value: \"22k\"}\n\
- sch.instance.move {indices, dx, dy}, sch.instance.delete {indices}, sch.wire.delete {indices}\n\
find_commands with area \"sch\", \"edit\", \"gfx\" or \"sym\" shows the others.",
    },
    Listed {
        id: "erc.run",
        reads: true,
        description: "Check the open schematic for electrical mistakes: unknown symbols, open pins, shorts, clashing names. Run it after editing and before simulating.",
    },
    Listed {
        id: "netlist.spice",
        reads: true,
        description: "Give the SPICE netlist of the open schematic, to check what will be simulated.",
    },
    Listed {
        id: "view.render",
        reads: true,
        description: "Draw the open sheet, to look at your own work. Use format \"png\" to get a picture.",
    },
    Listed {
        id: "sim.run",
        reads: false,
        description: "Simulate the open schematic with ngspice and load the results. It runs the analyses written on the sheet, or the one in `config`. The answer lists the signals; read them with sim_measure and sim_plot_render. `circuit`: \"both\" also runs the cells that have a layout with their wires.",
    },
    Listed {
        id: "sim.measure",
        reads: true,
        description: "Measure one signal of the last run: minimum, maximum, mean, RMS and peak to peak. With `threshold` it gives the times at which the signal crosses it, for delays and periods, and with `cursor_a` and `cursor_b` the values there. Names are as sim_run lists them, such as \"v(out)\".",
    },
    Listed {
        id: "sim.plot.render",
        reads: true,
        description: "Draw signals of the last run as a picture. Name the signals; a plot of all of them is hard to read.",
    },
    Listed {
        id: "hdl.test.run",
        reads: false,
        description: "Run the project's Verilog and VHDL testbenches, all or those in `tests`, and say which pass.",
    },
    Listed {
        id: "layout.batch",
        reads: false,
        description: "Change the open layout. The steps run in order as one undo step; when one fails, none is kept. Lengths are in micrometres. The usual steps:\n\
- layout.wire.add {legs: [{layer: \"67/20\", points: [[x, y], ...]}, ...]} draws a wire, with vias where the layer changes.\n\
- layout.via.add {lower, upper, at}, layout.ring.add {ids, kind}, layout.shape.add {layer, rect or text}\n\
- layout.edit.move {ids, dx, dy}, layout.edit.delete {ids}\n\
Start with run_command: layout.new, then layout.devices.place, which puts in every device of the open schematic. layout.tech.info tells the PDK's layers and least widths, layout.items the ids; find_commands with area \"layout\" shows the others.",
    },
    Listed {
        id: "layout.probe",
        reads: true,
        description: "Compare the open layout with the open schematic: which devices and nets are missing, what is still to be wired, and shorts. With `net`, `device` or `at` it finds one.",
    },
    Listed {
        id: "layout.render",
        reads: true,
        description: "Draw the open layout. Use format \"png\" to get a picture, and `view` to look closer.",
    },
    Listed {
        id: "verify.drc.klayout",
        reads: false,
        description: "Check the open layout, or a file, against the PDK's design rules with KLayout. Trust `status`: only \"clean\" is a pass. verify.drc.magic does the same with Magic.",
    },
    Listed {
        id: "verify.lvs.run",
        reads: false,
        description: "Compare the open layout, or a file, with the open schematic. Open the cell's own schematic first. When `notes` says that a supply gets its name in the testbench, open that and give `schematic_cell`. Trust `status`: only \"match\" is a pass.",
    },
];

/// The tools for `tools/list`. `assistant` holds them to what an assistant may use, and `files` adds
/// those that open and save files, for a server that has files of its own.
#[must_use]
pub fn listed_tools(assistant: bool, files: bool) -> Vec<Value> {
    let catalog = command_catalog();
    let mut tools = Vec::new();
    if files {
        tools.push(open_file_tool());
        tools.push(save_file_tool());
    }
    for listed in LISTED {
        if assistant && !is_assistant_allowed_command(listed.id) {
            continue;
        }
        if let Some(meta) = catalog.iter().find(|meta| meta.id == listed.id) {
            tools.push(json!({
                "name": command_id_to_tool_name(meta.id),
                "title": meta.label,
                "description": listed.description,
                "inputSchema": params_schema(meta),
                "annotations": { "readOnlyHint": listed.reads, "openWorldHint": false },
            }));
        }
    }
    tools.push(json!({
        "name": FIND_COMMANDS,
        "title": "Find Commands",
        "description": "Find LunarSchem commands that have no tool of their own, with the settings each takes. Run them with run_command, or, when `edits` is true, as steps of edit_batch or layout_batch. Without arguments it lists the areas.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "What you want to do, in a word or two, such as \"corners\" or \"make symbol\", or a command's id" },
                "area": { "type": "string", "description": "List every command of one area, such as \"sim\" or \"layout\"" }
            }
        },
        "annotations": { "readOnlyHint": true, "openWorldHint": false },
    }));
    tools.push(json!({
        "name": RUN_COMMAND,
        "title": "Run Command",
        "description": "Run any LunarSchem command by its id. Look its settings up with find_commands first.",
        "inputSchema": {
            "type": "object",
            "required": ["id"],
            "properties": {
                "id": { "type": "string", "description": "The command, such as \"sim.corners.run\"" },
                "params": { "type": "object", "description": "Its settings, as find_commands shows them" }
            }
        },
        "annotations": { "openWorldHint": false },
    }));
    tools
}

fn open_file_tool() -> Value {
    json!({
        "name": OPEN_FILE,
        "title": "Open File",
        "description": "Open a file to work on: a schematic or symbol (.lsch, .lsym, .sch, .sym), a layout (.gds, .mag, .def), a waveform (.raw, .vcd, .fst), or a workspace folder. The workspace around a design is found by itself, with its PDK and libraries. A layout and a schematic can be open together. For a new schematic, open the folder and run doc.new.",
        "inputSchema": {
            "type": "object",
            "required": ["path"],
            "properties": {
                "path": { "type": "string", "description": "The file or folder; an absolute path is safest" },
                "discard": { "type": "boolean", "description": "Open it although the open design has changes that are not saved" }
            }
        },
        "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false },
    })
}

fn save_file_tool() -> Value {
    json!({
        "name": SAVE_FILE,
        "title": "Save File",
        "description": "Save the open schematic or symbol with the subcircuit sheets changed below it, the open layout, or a Verilog source changed with hdl.source.edit. Edits are only in memory until then. The ending of `path` says which one it is.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Where to; left out, the files that the design and a changed layout were opened from. .lsch, .lsym, .sch or .sym for the design, .gds or .gds.gz for the layout" },
                "what": { "type": "string", "enum": ["design", "layout"], "description": "Only this one, when there is no `path`" },
                "overwrite": { "type": "boolean", "description": "Replace another file that is there, or one that was changed on disk since it was opened" }
            }
        },
        "annotations": { "readOnlyHint": false, "destructiveHint": true, "openWorldHint": false },
    })
}

/// The commands that match, as `find_commands` answers.
#[must_use]
pub fn find_commands(args: &Value, assistant: bool) -> Value {
    let catalog: Vec<CommandMeta> = command_catalog()
        .into_iter()
        .filter(|meta| !assistant || is_assistant_allowed_command(meta.id))
        .collect();
    let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
    let (query, area) = (text("query").trim(), text("area").trim());
    let area = area.trim_end_matches('.');
    let in_area = |id: &str| {
        area.is_empty()
            || id
                .strip_prefix(area)
                .is_some_and(|rest| rest.starts_with('.'))
    };

    if query.is_empty() && area.is_empty() {
        let mut areas: Map<String, Value> = Map::new();
        for meta in &catalog {
            let name = meta.id.split('.').next().unwrap_or(meta.id);
            let ids = areas.entry(name).or_insert_with(|| json!([]));
            if let Some(ids) = ids.as_array_mut() {
                ids.push(Value::from(meta.id));
            }
        }
        return json!({ "areas": areas });
    }
    if query.is_empty() {
        let found: Vec<Value> = catalog
            .iter()
            .filter(|meta| in_area(meta.id))
            .map(|meta| json!({ "id": meta.id, "does": meta.label, "edits": meta.edits() }))
            .collect();
        return json!({ "commands": found });
    }

    let mut scored: Vec<(u32, &CommandMeta)> = catalog
        .iter()
        .filter(|meta| in_area(meta.id))
        .filter_map(|meta| Some((score(meta, query)?, meta)))
        .collect();
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    let detailed: Vec<Value> = scored
        .iter()
        .take(MAX_DETAILED)
        .map(|(_, meta)| {
            json!({
                "id": meta.id,
                "does": meta.label,
                "edits": meta.edits(),
                "params": params_schema(meta),
            })
        })
        .collect();
    let named: Vec<&str> = scored
        .iter()
        .skip(MAX_DETAILED)
        .take(MAX_NAMED)
        .map(|(_, meta)| meta.id)
        .collect();
    json!({ "commands": detailed, "also": named })
}

/// How well `meta` fits the words of `query`; `None` when it does not.
fn score(meta: &CommandMeta, query: &str) -> Option<u32> {
    let query = query.to_lowercase();
    if query == meta.id || query == command_id_to_tool_name(meta.id) {
        return Some(1_000);
    }
    let label = meta.label.to_lowercase();
    let schema = meta.params_schema.to_string().to_lowercase();
    let words = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.len() > 1);
    let mut total = 0;
    for word in words {
        // "corners" also finds "corner", and "simulate" finds "simulation".
        let stem = word.get(..word.len().min(6)).unwrap_or(word);
        let stem = stem.strip_suffix('s').unwrap_or(stem);
        total += if meta.id.split(['.', '_']).any(|part| part == word) {
            12
        } else if meta.id.contains(stem) {
            8
        } else if label.contains(stem) {
            6
        } else if schema.contains(stem) {
            1
        } else {
            0
        };
    }
    (total > 0).then_some(total)
}

/// The settings of a command, with what an agent cannot guess filled in where the catalog only says "object".
#[must_use]
pub fn params_schema(meta: &CommandMeta) -> Value {
    let mut schema = meta.params_schema.clone();
    let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) else {
        return schema;
    };
    let mut fill = |key: &str, value: Value| {
        if let Some(slot) = properties.get_mut(key) {
            *slot = value;
        }
    };
    match meta.id {
        "doc.new" | "doc.load" => {
            let lose = "Go on although the open design has changes that are not saved";
            properties.insert(
                "discard".to_owned(),
                json!({ "type": "boolean", "description": lose }),
            );
        }
        "sim.config.set" => {
            fill("tran", tran());
            fill("ac", ac());
            fill("dc", dc());
        }
        "sim.corners.set" => fill("corners", corners()),
        id if id.starts_with("sim.") || id.starts_with("verify.") => fill("config", config()),
        _ => {}
    }
    schema
}

fn tran() -> Value {
    json!({
        "type": "object",
        "required": ["step", "stop"],
        "description": "Transient analysis, with times as in SPICE, such as { step: \"1n\", stop: \"10u\" }",
        "properties": {
            "step": { "type": "string" },
            "stop": { "type": "string" },
            "start": { "type": "string" },
            "max_step": { "type": "string" },
            "uic": { "type": "boolean", "description": "Start from the initial conditions of the parts" }
        }
    })
}

fn ac() -> Value {
    json!({
        "type": "object",
        "required": ["points", "f_start", "f_stop"],
        "description": "Frequency sweep, such as { points: 20, f_start: \"1\", f_stop: \"1g\" }. A source needs an AC value",
        "properties": {
            "sweep": { "type": "string", "enum": ["dec", "oct", "lin"] },
            "points": { "type": "integer", "description": "Per decade or octave, or all of them" },
            "f_start": { "type": "string" },
            "f_stop": { "type": "string" }
        }
    })
}

fn dc() -> Value {
    json!({
        "type": "object",
        "required": ["source", "start", "stop", "step"],
        "description": "Sweep of a source, such as { source: \"V1\", start: \"0\", stop: \"1.8\", step: \"10m\" }",
        "properties": {
            "source": { "type": "string" },
            "start": { "type": "string" },
            "stop": { "type": "string" },
            "step": { "type": "string" }
        }
    })
}

fn config() -> Value {
    json!({
        "type": "object",
        "description": "The analysis for this run. Left out, those on the sheet are run",
        "properties": {
            "mode": { "type": "string", "enum": ["auto", "op", "dc", "ac", "tran", "custom"], "description": "Give the matching `tran`, `ac` or `dc` with it" },
            "tran": tran(),
            "ac": ac(),
            "dc": dc(),
            "custom_directives": { "type": "string", "description": "SPICE lines, for mode custom" },
            "save_currents": { "type": "boolean" },
            "save_signals": { "type": "array", "items": { "type": "string" } },
            "extra_options": { "type": "array", "items": { "type": "string" } },
            "timeout_ms": { "type": "integer" },
            "method": { "type": "string", "enum": ["trap", "gear"] },
            "trtol": { "type": "number" }
        }
    })
}

fn corners() -> Value {
    json!({
        "type": "array",
        "items": {
            "type": "object",
            "required": ["name"],
            "properties": {
                "name": { "type": "string" },
                "enabled": { "type": "boolean" },
                "temp_c": { "type": "number", "description": "Temperature in degrees Celsius" },
                "lib_section": { "type": "string", "description": "Section of the PDK's models, such as \"ss\"" },
                "params": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Values for .param names" },
                "extra_directives": { "type": "array", "items": { "type": "string" }, "description": "More SPICE lines" }
            }
        }
    })
}

/// What an agent should know about settings it gave that `command_id` does not list. The engine reads past
/// them without a word, so that a wrong name looks like a setting that worked.
#[must_use]
pub fn unlisted_settings(command_id: &str, params: &Value) -> Vec<String> {
    let catalog = command_catalog();
    let mut notes = Vec::new();
    let mut check = |id: &str, params: &Value| {
        if let Some(meta) = catalog.iter().find(|meta| meta.id == id) {
            compare(id, "", &params_schema(meta), params, &mut notes);
        }
    };
    check(command_id, params);
    for step in batch_steps(params) {
        if let (Some(id), Some(params)) =
            (step.get("id").and_then(Value::as_str), step.get("params"))
        {
            check(id, params);
        }
    }
    notes.dedup();
    notes
}

/// The steps of a batch or a proposal.
pub(crate) fn batch_steps(params: &Value) -> impl Iterator<Item = &Value> {
    ["commands", "steps"]
        .into_iter()
        .filter_map(|key| params.get(key).and_then(Value::as_array))
        .flatten()
}

fn compare(id: &str, at: &str, schema: &Value, given: &Value, notes: &mut Vec<String>) {
    if let (Some(items), Some(schema)) = (given.as_array(), schema.get("items")) {
        for item in items {
            compare(id, at, schema, item, notes);
        }
        return;
    }
    let listed = schema.get("properties").and_then(Value::as_object);
    let (Some(listed), Some(given)) = (listed, given.as_object()) else {
        return;
    };
    for (key, value) in given {
        let path = format!("{at}{key}");
        match listed.get(key) {
            Some(schema) => compare(id, &format!("{path}."), schema, value, notes),
            None if schema.get("additionalProperties").is_some() => {}
            None => {
                let names: Vec<&str> = listed.keys().map(String::as_str).collect();
                let takes = if names.is_empty() {
                    "no settings".to_owned()
                } else {
                    names.join(", ")
                };
                notes.push(format!(
                    "Note: `{path}` is not a setting of {id}, so it probably did nothing. It takes: {takes}."
                ));
            }
        }
    }
}
