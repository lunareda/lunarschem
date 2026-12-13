// SPDX-License-Identifier: GPL-3.0-or-later
//! What the header readers return: a module or entity with its ports and parameters.
//!
//! A Verilog `module` and a VHDL `entity` describe the same thing from outside: a name,
//! a list of ports with a direction and a width, and a list of parameters (VHDL calls them
//! generics) with default values. Both readers fill the same [`HdlModule`], so the rest of
//! FerroSchem (symbols, netlists, co-simulation) does not care which language a block is in.

use serde::{Deserialize, Serialize};

/// The language a source file is written in, chosen by its extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HdlLanguage {
    Verilog,
    SystemVerilog,
    Vhdl,
}

impl HdlLanguage {
    /// The language for a file name, or `None` when the extension is not an HDL one.
    #[must_use]
    pub fn from_path(path: &str) -> Option<Self> {
        let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
        match ext.as_str() {
            "v" | "vh" | "vlog" | "verilog" => Some(Self::Verilog),
            "sv" | "svh" => Some(Self::SystemVerilog),
            "vhd" | "vhdl" => Some(Self::Vhdl),
            _ => None,
        }
    }

    /// True for Verilog and SystemVerilog.
    #[must_use]
    pub const fn is_verilog(self) -> bool {
        matches!(self, Self::Verilog | Self::SystemVerilog)
    }
}

/// Which way a port carries data, seen from inside the module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortDir {
    In,
    Out,
    InOut,
}

impl PortDir {
    /// The direction word a `.fsym` pin uses.
    #[must_use]
    pub const fn fsym_dir(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Out => "out",
            Self::InOut => "inout",
        }
    }
}

/// The bit range of a bus port: `[7:0]` in Verilog, `(7 downto 0)` in VHDL.
///
/// `left` is the index written first and `right` the one written second, so `[0:7]` and
/// `(0 to 7)` keep their order. A bus of width one written as `[0:0]` is still a bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BitRange {
    pub left: i64,
    pub right: i64,
}

impl BitRange {
    /// Number of bits, never zero.
    #[must_use]
    pub const fn width(self) -> u64 {
        self.left.abs_diff(self.right).saturating_add(1)
    }
}

/// One port of a module or entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HdlPort {
    pub name: String,
    pub dir: PortDir,
    /// The type as written, lower case for VHDL (`wire`, `logic`, `std_logic_vector`).
    /// Empty when Verilog gives no type.
    pub ty: String,
    /// The range as written (`WIDTH-1:0`), when the port is a bus.
    pub range_text: Option<String>,
    /// The range with parameter defaults filled in, when it could be worked out.
    pub range: Option<BitRange>,
    /// False for VHDL ports whose type is not a logic type (an integer, a record), which
    /// cannot become a schematic pin.
    pub is_logic: bool,
}

impl HdlPort {
    /// Number of bits: 1 for a scalar, the range width for a bus, `None` when the range
    /// depends on something the reader could not work out.
    #[must_use]
    pub fn width(&self) -> Option<u64> {
        match (&self.range_text, self.range) {
            (None, _) => Some(1),
            (Some(_), Some(range)) => Some(range.width()),
            (Some(_), None) => None,
        }
    }
}

/// A parameter (Verilog) or generic (VHDL) with its default value as written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HdlParam {
    pub name: String,
    /// The default value as written; empty when the declaration has none.
    pub default: String,
}

/// A Verilog module or VHDL entity as seen from outside.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HdlModule {
    pub name: String,
    pub language: HdlLanguage,
    pub ports: Vec<HdlPort>,
    pub params: Vec<HdlParam>,
    /// The 1-based line of the `module` or `entity` keyword.
    pub line: u32,
    /// True when the module has no ports, which is how a testbench usually looks.
    pub is_testbench_like: bool,
}

impl HdlModule {
    /// The port with this name. Verilog names are case sensitive, VHDL names are not.
    #[must_use]
    pub fn port(&self, name: &str) -> Option<&HdlPort> {
        self.ports.iter().find(|p| match self.language {
            HdlLanguage::Vhdl => p.name.eq_ignore_ascii_case(name),
            _ => p.name == name,
        })
    }
}
