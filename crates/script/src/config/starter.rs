// SPDX-License-Identifier: GPL-3.0-or-later
//! The files a new workspace starts with, for the app and for `lunarschem-cli new`.

use super::project::ProjectConfig;
use super::workspace::{WorkspaceFormat, to_text};

/// What a new workspace is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkspaceKind {
    /// Schematics in `designs`.
    #[default]
    Analog,
    /// Verilog in `rtl`, testbenches in `tb`, layouts in `layout`.
    Digital,
    /// Both.
    Mixed,
}

impl WorkspaceKind {
    pub const ALL: [Self; 3] = [Self::Analog, Self::Digital, Self::Mixed];

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Analog => "analog",
            Self::Digital => "digital",
            Self::Mixed => "mixed",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Analog => "Analog",
            Self::Digital => "Digital",
            Self::Mixed => "Mixed",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }

    #[must_use]
    pub const fn has_digital(self) -> bool {
        matches!(self, Self::Digital | Self::Mixed)
    }

    #[must_use]
    pub const fn has_schematics(self) -> bool {
        matches!(self, Self::Analog | Self::Mixed)
    }
}

/// A workspace to be made.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Starter {
    pub name: String,
    pub pdk: Option<String>,
    pub kind: WorkspaceKind,
    pub format: WorkspaceFormat,
    /// Schematics go to `designs`, not beside the settings file.
    pub designs_dir: bool,
}

/// Lines for `.gitignore`: this machine's settings and generated output are not committed.
const IGNORE_LINES: &[&str] = &[
    "lunarschem.local.toml",
    "lunarschem.local.yaml",
    "lunarschem.local.yml",
    "/simulation/",
    "/netlist/",
];

/// The first source of a digital workspace, which [`Starter::files`] puts in `rtl`.
pub const STARTER_SOURCE: &str = "rtl/counter.v";

const COUNTER: &str = "\
// A counter that counts up while it is enabled.
module counter #(
    parameter WIDTH = 8
) (
    input  wire             clk,
    input  wire             rst_n,
    input  wire             en,
    output reg  [WIDTH-1:0] count
);
    always @(posedge clk or negedge rst_n)
        if (!rst_n)
            count <= {WIDTH{1'b0}};
        else if (en)
            count <= count + 1'b1;
endmodule
";

const COUNTER_TEST: &str = "\
// Checks the counter. A test that calls $error or $fatal has failed.
`timescale 1ns / 1ps
module tb_counter;
    reg        clk = 1'b0;
    reg        rst_n = 1'b0;
    reg        en = 1'b0;
    wire [7:0] count;

    counter #(.WIDTH(8)) dut (
        .clk  (clk),
        .rst_n(rst_n),
        .en   (en),
        .count(count)
    );

    always #5 clk = ~clk;

    initial begin
        repeat (2) @(negedge clk);
        rst_n = 1'b1;
        en    = 1'b1;
        repeat (10) @(negedge clk);
        if (count !== 8'd10) $error(\"count is %0d after 10 clocks\", count);
        en = 1'b0;
        repeat (3) @(negedge clk);
        if (count !== 8'd10) $error(\"count changed while it was not enabled\");
        $finish;
    end
endmodule
";

impl Starter {
    /// The files to write, each with its path in the workspace. Folders come with their files.
    ///
    /// # Errors
    /// The settings cannot be written in the format asked for.
    pub fn files(&self) -> Result<Vec<(String, String)>, String> {
        let settings = format!("lunarschem.{}", self.format.extension());
        let mut files = vec![(settings, self.settings()?)];
        let mut file = |path: &str, text: &str| files.push((path.to_owned(), text.to_owned()));
        if self.kind.has_schematics() && self.designs_dir {
            file("designs/.gitkeep", "");
        }
        if self.kind.has_digital() {
            file(STARTER_SOURCE, COUNTER);
            file("tb/tb_counter.v", COUNTER_TEST);
            file("layout/.gitkeep", "");
        }
        Ok(files)
    }

    /// The settings file, with comments that show the other sections.
    ///
    /// # Errors
    /// The settings cannot be written in the format asked for.
    pub fn settings(&self) -> Result<String, String> {
        let pdk = self.pdk.as_deref().map_or_else(
            || "# name = \"sky130A\"".to_owned(),
            |name| format!("name = {}", toml_quote(name)),
        );
        let mut text = format!(
            "[workspace]\nschema = 1\n\n[project]\nname = {}\n\n[pdk]\n{pdk}\n# corner = \"tt\"\n",
            toml_quote(&self.name)
        );
        if self.kind.has_schematics() {
            let folder = if self.designs_dir { "designs" } else { "." };
            text.push_str(&format!("\n[libraries]\nsearch_paths = [\"{folder}\"]\n"));
        }
        if self.kind.has_digital() {
            text.push_str(
                "\n[digital]\n\
                 sources = [\"rtl/*.v\", \"rtl/*.sv\", \"tb/*.v\", \"tb/*.sv\", \"tb/*.py\"]\n\
                 default_testbench = \"tb_counter\"\n\
                 \n\
                 [digital.layout]\n\
                 top = \"counter\"\n\
                 clock_port = \"clk\"\n\
                 clock_period_ns = 20\n",
            );
        }
        text.push_str(
            "\n# [tools]\n\
             # Outside programs. Leave a tool out to have it found on PATH.\n\
             # ngspice = \"ngspice\"\n",
        );
        if self.kind.has_schematics() {
            text.push_str(
                "\n# [corners.tt]\n\
                 # lib = \"tt\"\n\
                 # temperature = 27\n\
                 \n\
                 # [testbenches.example]\n\
                 # file = \"designs/tb_example.sch\"\n\
                 # analysis = \"tran 1n 1u\"\n\
                 # corners = [\"tt\"]\n\
                 # limits = { \"v(out)\" = { min = 0, max = 1.8 } }\n",
            );
        }
        let ext = self.format.extension();
        let head = format!(
            "# LunarSchem workspace settings. Commit this file with the design.\n\
             # Paths for this machine only go in lunarschem.local.{ext}, which is not committed.\n"
        );
        match self.format {
            WorkspaceFormat::Toml => Ok(format!("{head}\n{text}")),
            WorkspaceFormat::Yaml => {
                let config = ProjectConfig::from_toml(&text).map_err(|e| e.to_string())?;
                Ok(head + &to_text(&config, WorkspaceFormat::Yaml)?)
            }
        }
    }
}

/// `text`, a `.gitignore`, with the lines a workspace needs. `None` when it has them all.
#[must_use]
pub fn with_ignore_lines(text: &str) -> Option<String> {
    let mut missing = IGNORE_LINES
        .iter()
        .filter(|line| !text.lines().any(|have| have.trim() == **line))
        .peekable();
    missing.peek()?;
    let mut out = text.to_owned();
    if out.is_empty() {
        out.push_str("# LunarSchem: this machine's settings and generated files\n");
    } else if !out.ends_with('\n') {
        out.push('\n');
    }
    for line in missing {
        out.push_str(line);
        out.push('\n');
    }
    Some(out)
}

/// `text` as a TOML string.
#[must_use]
pub fn toml_quote(text: &str) -> String {
    let escaped: String = text
        .chars()
        .filter(|c| !c.is_control())
        .flat_map(|c| {
            let escape = matches!(c, '"' | '\\').then_some('\\');
            escape.into_iter().chain(std::iter::once(c))
        })
        .collect();
    format!("\"{escaped}\"")
}

#[cfg(test)]
mod tests {
    use super::super::workspace::parse_workspace_text;
    use super::*;

    /// Each kind gives settings that read back, in both formats, whatever the name holds.
    #[test]
    fn every_starter_reads_back() -> Result<(), String> {
        for kind in WorkspaceKind::ALL {
            for format in [WorkspaceFormat::Toml, WorkspaceFormat::Yaml] {
                let starter = Starter {
                    name: "a \"quoted\" \\ name".to_owned(),
                    pdk: Some("sky130A".to_owned()),
                    kind,
                    format,
                    designs_dir: true,
                };
                let files = starter.files()?;
                let settings = files.first().ok_or("no settings")?;
                let config = parse_workspace_text(&settings.1, format, &settings.0)
                    .map_err(|e| e.to_string())?;
                assert_eq!(config.project.name.as_deref(), Some(starter.name.as_str()));
                assert_eq!(config.digital.sources.is_empty(), !kind.has_digital());
                let source = files.iter().any(|(path, _)| path == STARTER_SOURCE);
                assert_eq!(source, kind.has_digital());
            }
        }
        Ok(())
    }
}
