// SPDX-License-Identifier: GPL-3.0-or-later
//! A module whose layout is finished, as a cell of a bigger layout (ADR 0042).
//!
//! Its files are in `layout/<module>` of the project, as `hdl.layout.run` leaves them. The symbol of the
//! module gets the supply pins that the layout has and the code does not, LVS gets what is in the cell, and
//! the layout editor finds the cell to place.

use std::collections::{BTreeMap, BTreeSet};

use ferroschem_hdl::{HdlModule, VerilogReadOptions, read_verilog_modules};

use crate::Session;

/// Longest netlist of a finished layout read, in bytes.
const MAX_BLOCK_NETLIST: usize = 256 * 1024 * 1024;

impl Session {
    /// The folder with the finished layouts of the project.
    #[must_use]
    pub fn finished_layouts_folder(&self) -> Option<String> {
        let project = self.project_folder()?;
        Some(format!("{}/layout", project.trim_end_matches(['/', '\\'])))
    }

    /// The file of the finished layout of `module` that ends in `ending`.
    fn finished_file(&self, module: &str, ending: &str) -> Option<String> {
        let path = format!(
            "{}/{module}/{module}.{ending}",
            self.finished_layouts_folder()?
        );
        let bytes = self.tool_host.as_ref()?.read_file(&path, MAX_BLOCK_NETLIST);
        Some(String::from_utf8_lossy(&bytes.ok()?).into_owned())
    }

    /// The supply pins in the finished layout of `module`, which the module itself has not.
    pub(super) fn supply_pins(&self, module: &HdlModule) -> Vec<String> {
        let powered = self.finished_file(&module.name, "pnl.v");
        let read = powered
            .and_then(|text| read_verilog_modules(&text, &VerilogReadOptions::default()).ok());
        let made = read.into_iter().flatten().find(|m| m.name == module.name);
        let ports = made.into_iter().flat_map(|m| m.ports);
        ports
            .filter(|port| module.port(&port.name).is_none() && port.range_text.is_none())
            .map(|port| port.name)
            .collect()
    }

    /// Put what is in the finished layouts of `blocks` into their subcircuits in `spice`, which have only
    /// pins yet. A block that cannot be filled in is said in `problems`.
    pub(crate) fn fill_blocks(
        &self,
        spice: String,
        blocks: &[String],
        problems: &mut Vec<String>,
    ) -> String {
        if blocks.is_empty() {
            return spice;
        }
        let mut bodies: BTreeMap<String, String> = BTreeMap::new();
        for block in blocks {
            let pins = subcircuits(&spice).remove(block.as_str());
            let pins = pins.map(|own| own.pins).unwrap_or_default();
            let Some(netlist) = self.finished_file(block, "spice") else {
                problems.push(format!(
                    "`{block}` has no finished layout to compare with: make it in the Digital panel"
                ));
                continue;
            };
            let mut made = subcircuits(&netlist);
            let Some(own) = made.remove(block.as_str()) else {
                problems.push(format!("the netlist of the layout of `{block}` lacks it"));
                continue;
            };
            let names = |pins: &[&str]| -> BTreeSet<String> {
                pins.iter().map(|pin| pin.to_ascii_lowercase()).collect()
            };
            if names(&own.pins) != names(&pins) {
                problems.push(format!(
                    "the pins of `{block}` are not those of its finished layout ({}): make its symbol again",
                    own.pins.join(" ")
                ));
                continue;
            }
            // Cells without anything in them are of the PDK's libraries, which LVS adds by itself.
            let mut body = own.body.join("\n");
            let mut inner = String::new();
            for (name, cell) in made.iter().filter(|(_, cell)| !cell.body.is_empty()) {
                inner.push_str(&format!(
                    "\n.subckt {name} {}\n{}\n.ends\n",
                    cell.pins.join(" "),
                    cell.body.join("\n")
                ));
            }
            body.push_str("\n.ends\n");
            body.push_str(&inner);
            bodies.insert(block.clone(), body);
        }
        let mut out = String::with_capacity(spice.len());
        let mut lines = spice.lines();
        while let Some(line) = lines.next() {
            out.push_str(line);
            out.push('\n');
            let body = subcircuit_name(line).and_then(|name| bodies.remove(name));
            if let Some(body) = body {
                out.push_str(&body);
                // Its own `.ends` is in the body.
                lines.next();
            }
        }
        out
    }
}

/// A subcircuit of a netlist: its pins and its lines.
struct Subcircuit<'a> {
    pins: Vec<&'a str>,
    body: Vec<&'a str>,
}

fn subcircuit_name(line: &str) -> Option<&str> {
    let mut words = line.split_whitespace();
    let is_it = words.next()?.eq_ignore_ascii_case(".subckt");
    words.next().filter(|_| is_it)
}

/// The subcircuits of `text` by name. Comments are left out.
fn subcircuits(text: &str) -> BTreeMap<&str, Subcircuit<'_>> {
    let mut all = BTreeMap::new();
    let mut open: Option<(&str, Subcircuit<'_>)> = None;
    let mut in_pins = false;
    for line in text.lines().filter(|line| !line.starts_with('*')) {
        let words = line.split_whitespace();
        if let Some(name) = subcircuit_name(line) {
            let pins = words.skip(2).collect();
            let body = Vec::new();
            open = Some((name, Subcircuit { pins, body }));
            in_pins = true;
            continue;
        }
        let Some((_, cell)) = open.as_mut() else {
            continue;
        };
        if let Some(more) = line.strip_prefix('+').filter(|_| in_pins) {
            cell.pins.extend(more.split_whitespace());
            continue;
        }
        in_pins = false;
        let first = line.split_whitespace().next().unwrap_or_default();
        if first.eq_ignore_ascii_case(".ends") {
            all.extend(open.take());
        } else if !first.is_empty() {
            cell.body.push(line);
        }
    }
    all
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use serde_json::json;

    use crate::Session;

    /// A module with a finished layout: its symbol gets the supply pins, and LVS what is in the layout.
    #[test]
    fn a_finished_block_brings_its_supplies_and_its_netlist()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("ferroschem_block_{}", std::process::id()));
        let made = dir.join("layout/buf2");
        std::fs::create_dir_all(&made)?;
        std::fs::write(dir.join("ferroschem.toml"), "[project]\nname = \"chip\"\n")?;
        let code = "module buf2(input a, output y); assign y = a; endmodule\n";
        let powered =
            "module buf2(a, y, VPWR, VGND); input a; output y; inout VPWR; inout VGND; endmodule\n";
        std::fs::write(made.join("buf2.pnl.v"), powered)?;
        let netlist = "* made by a tool\n.subckt inv A VGND VPWR Y\n.ends\n.subckt buf2 VGND VPWR\n+ a y\nX1 a VGND VPWR n inv\nX2 n VGND VPWR y inv\n.ends\n";
        std::fs::write(made.join("buf2.spice"), netlist)?;

        let mut s = Session::new();
        s.set_tool_host(Some(std::sync::Arc::new(crate::native_tool_host())));
        s.open_workspace(&dir)?;
        let files = json!([{ "path": "rtl/buf2.v", "text": code }]);
        let symbol = s.execute(
            "hdl.symbol.generate",
            &json!({ "files": files, "module": "buf2" }),
        )?;
        let names: Vec<&str> = symbol["pins"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p["name"].as_str())
            .collect();
        assert_eq!(names, ["a", "y", "VPWR", "VGND"]);
        let sheet = "v {xschem version=3.4.8}\nC {buf2.fsym} 0 0 0 0 {name=U1}\n";
        s.execute("doc.load", &json!({ "name": "chip.sch", "text": sheet }))?;
        let side = s.document_side(None, true)?;
        std::fs::remove_dir_all(&dir)?;
        let (spice, problems) = (side.spice, side.problems);
        assert!(problems.is_empty(), "{problems:?}");
        // The pins stand in the order of the symbol; the empty cell comes from the PDK's library.
        assert!(
            spice.contains(".subckt buf2 a y VPWR VGND\nX1 a VGND VPWR n inv\n"),
            "{spice}"
        );
        assert!(!spice.contains(".subckt inv"), "{spice}");
        assert_eq!(spice.matches(".ends").count(), 2, "{spice}");
        Ok(())
    }
}
