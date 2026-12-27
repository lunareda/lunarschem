// SPDX-License-Identifier: GPL-3.0-or-later
//! The words for a program that a run needs and that is not installed, and which program they
//! name. A message can come through a bridge as plain text, so the words are all there is to go by.

pub(crate) const YOSYS: &str = "Drawing a schematic needs Yosys, which was not found";
pub(crate) const VERIBLE: &str = "Formatting needs Verible, which was not found";
pub(crate) const COCOTB: &str = "cocotb 2 is not installed";
pub(crate) const LIBRELANE: &str = "LibreLane was not found";
pub(crate) const LIBRELANE_TOOLS: &str = "LibreLane is installed without the tools it starts";
/// After the name of a program that could not be started.
pub(crate) const NOT_FOUND: &str = " was not found (looked for `";

/// A program that is not installed, by what it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingTool {
    /// Icarus Verilog, Verilator, GHDL or what they need.
    Simulator,
    Yosys,
    Verible,
    Cocotb,
    Librelane,
}

/// The program that `message` says is not installed.
#[must_use]
pub fn missing_tool(message: &str) -> Option<MissingTool> {
    let says = |words: &str| message.contains(words);
    if says(YOSYS) {
        Some(MissingTool::Yosys)
    } else if says(VERIBLE) {
        Some(MissingTool::Verible)
    } else if says(COCOTB) {
        Some(MissingTool::Cocotb)
    } else if says(LIBRELANE) || says(LIBRELANE_TOOLS) {
        Some(MissingTool::Librelane)
    } else {
        let (before, _) = message.split_once(NOT_FOUND)?;
        Some(if before.ends_with("cocotb") {
            MissingTool::Cocotb
        } else {
            MissingTool::Simulator
        })
    }
}
