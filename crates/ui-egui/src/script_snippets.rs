// SPDX-License-Identifier: GPL-3.0-or-later
//! Language selection and built-in starter snippets for the floating Script Console.

/// Active inline/macro language selected in the Script Console.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScriptLang {
    #[default]
    Lua,
    Tcl,
}

impl ScriptLang {
    /// Machine-readable language slug passed to `script.eval`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lua => "lua",
            Self::Tcl => "tcl",
        }
    }

    /// Short display label shown on the Script Console mode toggle.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Lua => "Lua",
            Self::Tcl => "Tcl",
        }
    }
}

/// Built-in starter circuit-generator or inspection snippet for the Script Console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptSnippet {
    pub id: &'static str,
    pub label: &'static str,
    pub lang: ScriptLang,
    pub code: &'static str,
}

pub(crate) const LUA_RC_LOWPASS_SNIPPET: &str = r#"-- Build a simulatable RC Low-Pass filter using built-in fundamentals
ferroschem.place("devices/vsource.sym", {-140, 20}, { props = { name = "V1", value = "dc 0 ac 1" } })
ferroschem.place("devices/gnd.sym", {-140, 50})
ferroschem.place("devices/res.sym", {40, -40}, { rot = 3, props = { name = "R1", value = "10k" } })
ferroschem.place("devices/capa.sym", {120, 20}, { props = { name = "C1", value = "100p" } })
ferroschem.place("devices/gnd.sym", {120, 80})
ferroschem.place("devices/code_shown.sym", {-140, -110}, { props = { name = "SPICE", value = ".ac dec 20 10 10Meg" } })

ferroschem.add_wire({-140, -10}, {-140, -40}, { lab = "VIN" })
ferroschem.add_wire({-140, -40}, {10, -40}, { lab = "VIN" })
ferroschem.add_wire({70, -40}, {160, -40}, { lab = "VOUT" })
ferroschem.add_wire({120, -40}, {120, -10}, { lab = "VOUT" })
ferroschem.add_wire({120, 50}, {120, 80}, { lab = "0" })

local nets = ferroschem.nets()
print("Built RC low-pass with " .. #nets.nets .. " nets")
return { instances = #ferroschem.list_instances(), nets = #nets.nets }
"#;

const LUA_DIVIDER_SNIPPET: &str = r#"-- Generate a 3-resistor ladder divider and print SPICE netlist
local values = { "1k", "2k", "3k" }
ferroschem.add_wire({0, -30}, {40, -30}, { lab = "VIN" })
for i, val in ipairs(values) do
    local y = (i - 1) * 60
    ferroschem.place("devices/res.sym", {0, y}, { props = { name = "R" .. i, value = val } })
    local net = (i == #values) and "0" or ("N" .. i)
    ferroschem.add_wire({0, y + 30}, {40, y + 30}, { lab = net })
end
local spice = ferroschem.netlist_spice({})
print(spice.spice)
return { resistors = #values }
"#;

const LUA_INSPECT_SNIPPET: &str = r#"-- Inspect active sheet instances and connectivity
local insts = ferroschem.list_instances()
local nets = ferroschem.nets()
print("Instances: " .. #insts .. ", Nets: " .. #nets.nets)
for _, inst in ipairs(insts) do
    print("  " .. (inst.name or "?") .. " -> " .. (inst.symbol or "?"))
end
return { instances = #insts, nets = #nets.nets }
"#;

pub(crate) const TCL_PDK_VARS_SNIPPET: &str = r#"# Inspect loaded PDK variables and hierarchy path
puts "sim_sch_path = [xschem get sim_sch_path]"
foreach v {SKYWATER_MODELS GF180MCU_MODELS IHP_MODELS} {
    if {[info exists ::$v]} {
        puts "$v = [set ::$v]"
    }
}
expr {1 + 2}
"#;

const TCL_ENG_MATH_SNIPPET: &str = r#"# Engineering notation helpers (matching xschem)
set r [expr {[from_eng 10k] * 2}]
set c [from_eng 100p]
set fc [expr {1.0 / (2.0 * 3.141592653589793 * $r * $c)}]
puts "R = [to_eng $r] ohm"
puts "fc = [to_eng $fc] Hz"
to_eng $fc
"#;

const STARTER_SNIPPETS: &[ScriptSnippet] = &[
    ScriptSnippet {
        id: "lua_rc_lowpass",
        label: "Lua: Build RC Low-Pass",
        lang: ScriptLang::Lua,
        code: LUA_RC_LOWPASS_SNIPPET,
    },
    ScriptSnippet {
        id: "lua_divider",
        label: "Lua: Resistor Ladder + SPICE",
        lang: ScriptLang::Lua,
        code: LUA_DIVIDER_SNIPPET,
    },
    ScriptSnippet {
        id: "lua_inspect",
        label: "Lua: Inspect Instances & Nets",
        lang: ScriptLang::Lua,
        code: LUA_INSPECT_SNIPPET,
    },
    ScriptSnippet {
        id: "tcl_pdk_vars",
        label: "Tcl: Inspect PDK Vars & Path",
        lang: ScriptLang::Tcl,
        code: TCL_PDK_VARS_SNIPPET,
    },
    ScriptSnippet {
        id: "tcl_eng_math",
        label: "Tcl: RC Cutoff (from_eng / to_eng)",
        lang: ScriptLang::Tcl,
        code: TCL_ENG_MATH_SNIPPET,
    },
];

/// Return all built-in starter snippets exposed in the Script Console `Snippets` menu.
#[must_use]
pub const fn starter_snippets() -> &'static [ScriptSnippet] {
    STARTER_SNIPPETS
}
