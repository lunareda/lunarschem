// SPDX-License-Identifier: GPL-3.0-or-later
//! `lunarschem-cli hdl symbol`, and `hdl sim --schematic` on a schematic of blocks made
//! from Verilog modules. The run skips when Icarus Verilog is not installed.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

const COUNTER_V: &str = include_str!("../../../crates/hdl/tests/fixtures/counter.v");
const STIM_V: &str = "`timescale 1ns/1ps\nmodule stim (output reg clk, output reg rst, output reg en);\n  initial begin clk = 0; rst = 1; en = 1; #12 rst = 0; #200 $finish; end\n  always #5 clk = ~clk;\nendmodule\n";

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Result<Self, std::io::Error> {
        let dir =
            std::env::temp_dir().join(format!("lunarschem_hdl_cli_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("rtl"))?;
        fs::write(dir.join("rtl/counter.v"), COUNTER_V)?;
        fs::write(dir.join("rtl/stim.v"), STIM_V)?;
        Ok(Self(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(args: &[&str]) -> Result<Output, std::io::Error> {
    Command::new(env!("CARGO_BIN_EXE_lunarschem-cli"))
        .args(args)
        .output()
}

fn has_icarus() -> bool {
    let answer = Command::new("iverilog").arg("-V").output();
    let found = answer.is_ok_and(|o| o.status.success());
    if !found {
        eprintln!("skipping: Icarus Verilog is not installed");
    }
    found
}

/// `hdl symbol --json` for `module`, with the project's sources named.
fn make_symbol(dir: &Path, module: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let project = dir.to_string_lossy();
    let out = cli(&[
        "hdl",
        "symbol",
        "--module",
        module,
        "--project",
        &project,
        "rtl/*.v",
        "--json",
    ])?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(serde_json::from_slice(&out.stdout)?)
}

fn pin(symbol: &Value, name: &str) -> Result<(f64, f64), String> {
    symbol["pins"]
        .as_array()
        .and_then(|pins| pins.iter().find(|p| p["name"] == name))
        .and_then(|p| Some((p["at"][0].as_f64()?, p["at"][1].as_f64()?)))
        .ok_or_else(|| format!("no pin {name} in {symbol}"))
}

#[test]
fn hdl_symbol_writes_beside_the_sources_and_keeps_an_existing_file() -> TestResult {
    let tmp = TempDir::new("symbol")?;
    let made = make_symbol(&tmp.0, "counter")?;
    let written = tmp.0.join("counter.lsym");
    assert_eq!(made["written"], written.to_string_lossy().as_ref());
    let text = fs::read_to_string(&written)?;
    assert!(text.contains("(prop \"hdl_module\" \"counter\")"), "{text}");

    let project = tmp.0.to_string_lossy();
    let again = cli(&[
        "hdl",
        "symbol",
        "--module",
        "counter",
        "--project",
        &project,
        "rtl/*.v",
    ])?;
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("--force"));
    let forced = cli(&[
        "hdl",
        "symbol",
        "--module",
        "counter",
        "--project",
        &project,
        "rtl/*.v",
        "--force",
    ])?;
    assert!(forced.status.success());
    Ok(())
}

#[test]
fn hdl_sim_runs_a_schematic_of_blocks() -> TestResult {
    if !has_icarus() {
        return Ok(());
    }
    let tmp = TempDir::new("schematic")?;
    let stim = make_symbol(&tmp.0, "stim")?;
    let counter = make_symbol(&tmp.0, "counter")?;
    let mut sch = String::from(
        "v {xschem version=3.4.8}\nC {stim.lsym} 0 0 0 0 {name=U1}\nC {counter.lsym} 400 0 0 0 {name=U2 WIDTH=4}\n",
    );
    for net in ["clk", "rst", "en"] {
        let (x1, y1) = pin(&stim, net)?;
        let (x2, y2) = pin(&counter, net)?;
        sch.push_str(&format!("N {x1} {y1} {} {y2} {{lab={net}}}\n", x2 + 400.0));
    }
    let sch_path = tmp.0.join("count_top.sch");
    fs::write(&sch_path, sch)?;

    let project = tmp.0.to_string_lossy();
    let schematic = sch_path.to_string_lossy();
    let out = cli(&[
        "hdl",
        "sim",
        "--project",
        &project,
        "--schematic",
        &schematic,
        "--dump",
        "vcd",
        "--json",
    ])?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run: Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(run["top"], "count_top", "{run}");
    assert!(
        run["loaded"]["plots"][0]["digital"]
            .to_string()
            .contains("count_top.U2"),
        "{run}"
    );
    Ok(())
}

/// A new digital workspace starts empty with rtl/, tb/ and layout/; adding a design and testbench
/// passes `hdl test`, and a broken design fails. The settings are read in both formats.
#[test]
fn a_new_digital_workspace_is_tested() -> TestResult {
    if !has_icarus() {
        return Ok(());
    }
    let tmp = TempDir::new("starter")?;
    let dir = tmp.0.join("chip");
    let chip = dir.to_string_lossy();
    let new = ["new", &chip, "--kind", "digital", "--yaml", "--no-git"];
    assert!(cli(&new)?.status.success());
    assert!(dir.join("rtl").is_dir() && dir.join("tb").is_dir() && dir.join("layout").is_dir());
    let source = dir.join("rtl/counter.v");
    let tb = dir.join("tb/tb_counter.v");
    fs::write(&source, COUNTER_V)?;
    fs::write(
        &tb,
        "`timescale 1ns/1ps\nmodule tb_counter;\n  reg clk = 0; reg rst = 1; reg en = 1; wire [3:0] q;\n  counter dut(.clk(clk), .rst(rst), .en(en), .q(q));\n  always #5 clk = ~clk;\n  initial begin\n    repeat (2) @(negedge clk); rst = 0;\n    repeat (5) @(negedge clk);\n    if (q !== 4'd5) $error(\"bad q=%0d\", q);\n    $finish;\n  end\nendmodule\n",
    )?;
    let test = ["hdl", "test", "--project", &chip, "--json"];
    let report: Value = serde_json::from_slice(&cli(&test)?.stdout)?;
    assert_eq!(
        (&report["ok"], &report["passed"]),
        (&true.into(), &1.into()),
        "{report}"
    );

    let wrong = fs::read_to_string(&source)?.replace("q + 1'b1", "q + 2'd2");
    fs::write(&source, wrong)?;
    let out = cli(&test)?;
    assert_eq!(out.status.code(), Some(2));
    let report: Value = serde_json::from_slice(&out.stdout)?;
    let first = &report["results"][0]["diagnostics"][0];
    assert_eq!(first["file"], "tb/tb_counter.v", "{report}");
    Ok(())
}

/// The program named in the workspace file was left out, and the one on `PATH` ran instead.
#[test]
fn a_test_uses_the_tools_of_the_workspace() -> TestResult {
    let tmp = TempDir::new("tools")?;
    fs::write(
        tmp.0.join("lunarschem.toml"),
        "[workspace]\nschema = 1\n[digital]\nsources = [\"rtl/*.v\"]\n[tools]\niverilog = \"/no/such/icarus\"\n",
    )?;
    let out = cli(&["hdl", "test", "stim", "--project", &tmp.0.to_string_lossy()])?;
    let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("FAIL stim\n"), "{said}");
    assert!(said.contains("/no/such/icarus"), "{said}");
    Ok(())
}

/// `--workspace` did nothing for `hdl`, and a folder inside the workspace found no sources.
#[test]
fn hdl_uses_the_workspace_given_or_the_one_above() -> TestResult {
    let tmp = TempDir::new("workspace")?;
    fs::write(
        tmp.0.join("lunarschem.toml"),
        "[digital]\nsources = [\"rtl/*.v\"]\n",
    )?;
    let given = cli(&["hdl", "sources", "--workspace", &tmp.0.to_string_lossy()])?;
    assert!(String::from_utf8_lossy(&given.stdout).contains("counter"));
    let inside = Command::new(env!("CARGO_BIN_EXE_lunarschem-cli"))
        .current_dir(tmp.0.join("rtl"))
        .args(["hdl", "sources"])
        .output()?;
    assert!(String::from_utf8_lossy(&inside.stdout).contains("counter"));
    Ok(())
}

/// The waveform went with the run's folder, and a testbench with nothing to record was an error.
#[test]
fn hdl_sim_keeps_a_waveform_and_needs_none() -> TestResult {
    if !has_icarus() {
        return Ok(());
    }
    let tmp = TempDir::new("waves")?;
    let folder = tmp.0.to_string_lossy();
    let wave = tmp.0.join("out/w.vcd");
    let file = wave.to_string_lossy();
    let kept = [
        "hdl",
        "sim",
        "rtl/*.v",
        "--project",
        &folder,
        "--top",
        "stim",
    ];
    let out = cli(&[&kept[..], &["--dump-out", &file]].concat())?;
    assert!(out.status.success());
    assert!(fs::read_to_string(&wave)?.contains("$var"));

    fs::create_dir_all(tmp.0.join("bare"))?;
    fs::write(
        tmp.0.join("bare/t.v"),
        "module t; initial begin #5 $display(\"HI\"); $finish; end endmodule\n",
    )?;
    let bare = tmp.0.join("bare");
    let out = cli(&["hdl", "sim", "t.v", "--project", &bare.to_string_lossy()])?;
    let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");

    // Code beside the named file is checked too, and the message says why.
    fs::write(
        bare.join("other.v"),
        "module o; initial $system(\"ls\"); endmodule\n",
    )?;
    let out = cli(&["hdl", "sim", "t.v", "--project", &bare.to_string_lossy()])?;
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        said.contains("did not name") && said.contains("--trusted"),
        "{said}"
    );
    Ok(())
}
