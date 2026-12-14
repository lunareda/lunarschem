// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli hdl symbol`, and `hdl sim --schematic` on a schematic of blocks made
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
            std::env::temp_dir().join(format!("ferroschem_hdl_cli_{name}_{}", std::process::id()));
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
    Command::new(env!("CARGO_BIN_EXE_ferroschem-cli"))
        .args(args)
        .output()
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
    let written = tmp.0.join("counter.fsym");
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
    let icarus = Command::new("iverilog")
        .arg("-V")
        .output()
        .is_ok_and(|o| o.status.success());
    if !icarus {
        eprintln!("skipping: Icarus Verilog is not installed");
        return Ok(());
    }
    let tmp = TempDir::new("schematic")?;
    let stim = make_symbol(&tmp.0, "stim")?;
    let counter = make_symbol(&tmp.0, "counter")?;
    let mut sch = String::from(
        "v {xschem version=3.4.8}\nC {stim.fsym} 0 0 0 0 {name=U1}\nC {counter.fsym} 400 0 0 0 {name=U2 WIDTH=4}\n",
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
