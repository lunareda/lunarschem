// SPDX-License-Identifier: GPL-3.0-or-later
//! The outside programs and folders LunarSchem knows about, with the names used for them in
//! the workspace file, in the environment and on screen.

use serde::{Deserialize, Serialize};

/// Whether a [`Tool`] entry names a program to run or a folder to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolKind {
    Program,
    Folder,
}

/// An outside program or folder LunarSchem can use. The order is the order on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    Ngspice,
    NgspiceScripts,
    NgspiceLibs,
    Openvaf,
    Cc,
    Iverilog,
    Vvp,
    Verilator,
    Ghdl,
    Magic,
    Netgen,
    Klayout,
    Librelane,
    Openroad,
    /// Reads Verilog as registers and operations.
    Yosys,
    /// Verible's formatter for Verilog and SystemVerilog.
    Verible,
    Docker,
    Python,
    Tclsh,
    PdkRoot,
}

impl Tool {
    /// Every tool, in the order shown on the Tools page and by `doctor`.
    pub const ALL: [Self; 20] = [
        Self::Ngspice,
        Self::NgspiceScripts,
        Self::NgspiceLibs,
        Self::Openvaf,
        Self::Cc,
        Self::Iverilog,
        Self::Vvp,
        Self::Verilator,
        Self::Ghdl,
        Self::Magic,
        Self::Netgen,
        Self::Klayout,
        Self::Librelane,
        Self::Openroad,
        Self::Yosys,
        Self::Verible,
        Self::Docker,
        Self::Python,
        Self::Tclsh,
        Self::PdkRoot,
    ];

    /// The key in the workspace file's `[tools]` table and in `--tool key=path`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Ngspice => "ngspice",
            Self::NgspiceScripts => "ngspice_scripts",
            Self::NgspiceLibs => "ngspice_libs",
            Self::Openvaf => "openvaf",
            Self::Cc => "cc",
            Self::Iverilog => "iverilog",
            Self::Vvp => "vvp",
            Self::Verilator => "verilator",
            Self::Ghdl => "ghdl",
            Self::Magic => "magic",
            Self::Netgen => "netgen",
            Self::Klayout => "klayout",
            Self::Librelane => "librelane",
            Self::Openroad => "openroad",
            Self::Yosys => "yosys",
            Self::Verible => "verible",
            Self::Docker => "docker",
            Self::Python => "python",
            Self::Tclsh => "tclsh",
            Self::PdkRoot => "pdk_root",
        }
    }

    /// The tool with workspace key `key`.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        let key = key.trim().to_ascii_lowercase().replace('-', "_");
        Self::ALL.into_iter().find(|t| t.key() == key)
    }

    /// The environment variable that names it, as each runner read before.
    #[must_use]
    pub const fn env_var(self) -> &'static str {
        match self {
            Self::Ngspice => "NGSPICE_BIN",
            Self::NgspiceScripts => "LUNARSCHEM_NGSPICE_SCRIPTS",
            Self::NgspiceLibs => "LUNARSCHEM_NGSPICE_LIBS",
            Self::Openvaf => "OPENVAF_BIN",
            Self::Cc => "CC",
            Self::Iverilog => "IVERILOG_BIN",
            Self::Vvp => "VVP_BIN",
            Self::Verilator => "VERILATOR_BIN",
            Self::Ghdl => "GHDL_BIN",
            Self::Magic => "MAGIC_BIN",
            Self::Netgen => "NETGEN_BIN",
            Self::Klayout => "KLAYOUT_BIN",
            Self::Librelane => "LIBRELANE_BIN",
            Self::Openroad => "OPENROAD_BIN",
            Self::Yosys => "YOSYS_BIN",
            Self::Verible => "VERIBLE_BIN",
            Self::Docker => "DOCKER_BIN",
            Self::Python => "LUNARSCHEM_PYTHON_BIN",
            Self::Tclsh => "TCLSH_BIN",
            Self::PdkRoot => "PDK_ROOT",
        }
    }

    /// The program's usual name, looked for on `PATH`; `None` for a folder.
    #[must_use]
    pub const fn program_name(self) -> Option<&'static str> {
        self.program_names().first().copied()
    }

    /// Every name the program goes by on this system, the preferred one first; empty for a folder.
    ///
    /// Windows builds differ: ngspice's plain name opens a window there and waits for the user,
    /// so its console program comes first.
    #[must_use]
    pub const fn program_names(self) -> &'static [&'static str] {
        if cfg!(windows) {
            match self {
                Self::Ngspice => return &["ngspice_con", "ngspice"],
                Self::Cc => return &["cc", "gcc", "clang"],
                // `verilator` is a Perl script there, which Windows cannot start.
                Self::Verilator => return &["verilator_bin"],
                Self::Klayout => return &["klayout", "klayout_app"],
                Self::Python => return &["python", "python3"],
                _ => {}
            }
        }
        match self {
            Self::Ngspice => &["ngspice"],
            // The maintained releases (OpenVAF-Reloaded) call their program `openvaf-r`.
            Self::Openvaf => &["openvaf", "openvaf-r"],
            Self::Cc => &["cc"],
            Self::Iverilog => &["iverilog"],
            Self::Vvp => &["vvp"],
            Self::Verilator => &["verilator"],
            Self::Ghdl => &["ghdl"],
            Self::Magic => &["magic"],
            // Debian and Ubuntu call it `netgen-lvs`: their `netgen` is a mesh generator.
            Self::Netgen => &["netgen", "netgen-lvs"],
            Self::Klayout => &["klayout"],
            Self::Librelane => &["librelane"],
            Self::Openroad => &["openroad"],
            Self::Yosys => &["yosys"],
            Self::Verible => &["verible-verilog-format"],
            Self::Docker => &["docker", "podman"],
            Self::Python => &["python3"],
            Self::Tclsh => &["tclsh"],
            Self::NgspiceScripts | Self::NgspiceLibs | Self::PdkRoot => &[],
        }
    }

    #[must_use]
    pub const fn kind(self) -> ToolKind {
        match self.program_name() {
            Some(_) => ToolKind::Program,
            None => ToolKind::Folder,
        }
    }

    /// The name shown in the app.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ngspice => "ngspice",
            Self::NgspiceScripts => "ngspice scripts folder",
            Self::NgspiceLibs => "ngspice code model folder",
            Self::Openvaf => "OpenVAF (Verilog-A)",
            Self::Cc => "C compiler (XSPICE code models)",
            Self::Iverilog => "Icarus Verilog compiler",
            Self::Vvp => "Icarus Verilog runtime (vvp)",
            Self::Verilator => "Verilator",
            Self::Ghdl => "GHDL",
            Self::Magic => "Magic",
            Self::Netgen => "Netgen",
            Self::Klayout => "KLayout",
            Self::Librelane => "LibreLane (Verilog to layout)",
            Self::Openroad => "OpenROAD",
            Self::Yosys => "Yosys",
            Self::Verible => "Verible",
            Self::Docker => "Docker or Podman (LibreLane without its tools installed)",
            Self::Python => "Python",
            Self::Tclsh => "Tcl shell",
            Self::PdkRoot => "PDK root folder",
        }
    }

    /// The argument that makes the program print its version, if it has one.
    #[must_use]
    pub const fn version_args(self) -> Option<&'static [&'static str]> {
        match self {
            Self::Ngspice => Some(&["-v"]),
            Self::Iverilog => Some(&["-V"]),
            Self::Vvp => Some(&["-V"]),
            Self::Openroad => Some(&["-version"]),
            Self::Yosys => Some(&["-V"]),
            Self::Verible => Some(&["--version"]),
            Self::Magic => Some(&["-dnull", "-noconsole", "--version"]),
            // It opens its window for `--version`, and without a screen prints an error instead.
            Self::Klayout => Some(&["-v"]),
            Self::Netgen => None,
            Self::Tclsh => None,
            Self::Openvaf
            | Self::Cc
            | Self::Verilator
            | Self::Ghdl
            | Self::Librelane
            | Self::Docker
            | Self::Python => Some(&["--version"]),
            Self::NgspiceScripts | Self::NgspiceLibs | Self::PdkRoot => None,
        }
    }
}
