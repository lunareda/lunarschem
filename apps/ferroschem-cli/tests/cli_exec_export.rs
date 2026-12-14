// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end integration tests for `ferroschem-cli` `export` and `exec` pipelines.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ferroschem_cli_exec_{prefix}_{}_{}",
            std::process::id(),
            id
        ));
        fs::create_dir_all(&dir)?;
        Ok(Self { path: dir })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn cli_bin() -> &'static str {
    env!("CARGO_BIN_EXE_ferroschem-cli")
}

fn write_rc_symbol_lib(lib_root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let devices = lib_root.join("devices");
    fs::create_dir_all(&devices)?;

    fs::write(
        devices.join("ipin.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=ipin format=\"*.ipin @lab\" template=\"name=p1 lab=xxx\"}\nV {}\nS {}\nE {}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n",
    )?;
    fs::write(
        devices.join("opin.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=opin format=\"*.opin @lab\" template=\"name=p1 lab=xxx\"}\nV {}\nS {}\nE {}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=in}\n",
    )?;
    fs::write(
        devices.join("gnd.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=label global=ground template=\"name=l1 lab=0\"}\nV {}\nS {}\nE {}\nB 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n",
    )?;
    fs::write(
        devices.join("res.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=resistor format=\"@name @pinlist @value m=@m\" template=\"name=R1 value=1k m=1\"}\nV {}\nS {}\nE {}\nL 4 0 -30 0 30 {}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n",
    )?;
    fs::write(
        devices.join("capa.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=capacitor format=\"@name @pinlist @value m=@m\" template=\"name=C1 value=1p m=1\"}\nV {}\nS {}\nE {}\nL 4 -10 -6 10 -6 {}\nL 4 -10 6 10 6 {}\nB 5 -2.5 -32.5 2.5 -27.5 {name=p dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=m dir=inout}\n",
    )?;
    Ok(())
}

#[test]
fn export_round_trips_between_xschem_and_native() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("export")?;
    let input_sch = tmp.path().join("input.sch");
    let out_fsch = tmp.path().join("out.fsch");
    let back_sch = tmp.path().join("back.sch");

    fs::write(
        &input_sch,
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nV {}\nS {}\nE {}\nN 0 0 40 0 {lab=VIN}\n",
    )?;

    let to_native = Command::new(cli_bin())
        .args([
            "export",
            &input_sch.to_string_lossy(),
            "-o",
            &out_fsch.to_string_lossy(),
            "--json",
        ])
        .output()?;
    assert!(
        to_native.status.success(),
        "export to .fsch failed: {}",
        String::from_utf8_lossy(&to_native.stderr)
    );
    let json_summary: Value = serde_json::from_slice(&to_native.stdout)?;
    assert_eq!(json_summary["format"], "native");
    assert_eq!(json_summary["kind"], "schematic");
    let native_text = fs::read_to_string(&out_fsch)?;
    assert!(native_text.contains("(ferroschem_sch"));

    let to_xschem = Command::new(cli_bin())
        .args([
            "export",
            &out_fsch.to_string_lossy(),
            "-o",
            &back_sch.to_string_lossy(),
        ])
        .output()?;
    assert!(
        to_xschem.status.success(),
        "export to .sch failed: {}",
        String::from_utf8_lossy(&to_xschem.stderr)
    );
    let back_text = fs::read_to_string(&back_sch)?;
    assert!(back_text.contains("N 0 0 40 0"));
    assert!(back_text.contains("lab=VIN"));

    // Confirm netlist subcommand reads the round-tripped schematic cleanly.
    let net = Command::new(cli_bin())
        .args(["netlist", &back_sch.to_string_lossy()])
        .output()?;
    assert!(
        net.status.success(),
        "netlist on round-tripped .sch failed: {}",
        String::from_utf8_lossy(&net.stderr)
    );
    Ok(())
}

#[test]
fn exec_new_batch_builds_rc_circuit_exports_renders_png_and_netlists_spice()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("exec_rc")?;
    write_rc_symbol_lib(tmp.path())?;

    let out_fsch = tmp.path().join("rc_lowpass.fsch");
    let out_png = tmp.path().join("rc_lowpass.png");
    let out_spice = tmp.path().join("rc_lowpass.spice");

    let batch_json = r#"[
        { "id": "sch.instance.place", "params": { "symbol": "devices/ipin.sym", "pos": [0.0, 0.0], "props": { "lab": "VIN" } } },
        { "id": "sch.instance.place", "params": { "symbol": "devices/res.sym", "pos": [70.0, 0.0], "rot": 1, "snap": false, "props": { "value": "10k" } } },
        { "id": "sch.instance.place", "params": { "symbol": "devices/capa.sym", "pos": [140.0, 70.0], "snap": false, "props": { "value": "1n" } } },
        { "id": "sch.instance.place", "params": { "symbol": "devices/opin.sym", "pos": [180.0, 0.0], "props": { "lab": "VOUT" } } },
        { "id": "sch.instance.place", "params": { "symbol": "devices/gnd.sym", "pos": [140.0, 140.0] } },
        { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [40.0, 0.0], "lab": "VIN" } },
        { "id": "sch.wire.add", "params": { "a": [100.0, 0.0], "b": [180.0, 0.0], "lab": "VOUT" } },
        { "id": "sch.wire.add", "params": { "a": [140.0, 0.0], "b": [140.0, 40.0] } },
        { "id": "sch.wire.add", "params": { "a": [140.0, 100.0], "b": [140.0, 140.0], "lab": "0" } }
    ]"#;

    let mut child = Command::new(cli_bin())
        .args([
            "exec",
            "--new",
            "--name",
            "rc_lowpass.fsch",
            "--lib",
            &tmp.path().to_string_lossy(),
            "--batch",
            "-",
            "--batch-label",
            "Build RC lowpass",
            "-o",
            &out_fsch.to_string_lossy(),
            "--render",
            &out_png.to_string_lossy(),
            "--netlist",
            &out_spice.to_string_lossy(),
            "--json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(batch_json.as_bytes())?;
    }
    let output = child.wait_with_output()?;
    assert!(
        output.status.success(),
        "exec pipeline failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let summary: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(summary["document"], "rc_lowpass.fsch");
    let rev = summary["revision"].as_u64().ok_or("missing revision")?;
    assert!(rev > 0);
    assert_eq!(summary["steps"][0]["id"], "edit.batch");

    let saved_text = fs::read_to_string(&out_fsch)?;
    assert!(saved_text.contains("(ferroschem_sch"));
    assert!(saved_text.contains("devices/res.sym"));

    let png_bytes = fs::read(&out_png)?;
    assert!(png_bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));

    let spice_text = fs::read_to_string(&out_spice)?;
    assert!(
        spice_text.contains("R1 VOUT VIN 10k m=1") || spice_text.contains("R1 VIN VOUT 10k m=1"),
        "unexpected spice:\n{spice_text}"
    );
    assert!(
        spice_text.contains("C1 VOUT 0 1n m=1"),
        "unexpected spice:\n{spice_text}"
    );
    Ok(())
}

#[test]
fn exec_opens_existing_file_runs_cmd_and_saves_xschem() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("exec_edit")?;
    write_rc_symbol_lib(tmp.path())?;

    let initial_sch = tmp.path().join("initial.sch");
    let modified_sch = tmp.path().join("modified.sch");
    fs::write(
        &initial_sch,
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nV {}\nS {}\nE {}\n\
         C {devices/ipin.sym} 0 0 0 0 {name=p1 lab=VIN}\n\
         C {devices/res.sym} 70 0 1 0 {name=R1 value=10k m=1}\n",
    )?;

    let out = Command::new(cli_bin())
        .args([
            "exec",
            &initial_sch.to_string_lossy(),
            "--lib",
            &tmp.path().to_string_lossy(),
            "--cmd",
            "sch.prop.set",
            r#"{"target":{"kind":"instance","index":1},"key":"value","value":"22k"}"#,
            "-o",
            &modified_sch.to_string_lossy(),
        ])
        .output()?;
    assert!(
        out.status.success(),
        "exec edit failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let modified_text = fs::read_to_string(&modified_sch)?;
    assert!(modified_text.contains("value=22k"));
    Ok(())
}

#[test]
fn exec_output_writes_the_top_sheet_after_descending() -> Result<(), Box<dyn std::error::Error>> {
    // `-o` used to write the sheet shown, so a batch that descended into a
    // subcircuit wrote the child sheet over the output meant for the top.
    let tmp = TempDirGuard::new("exec_descend")?;
    let top = tmp.path().join("top.sch");
    let out_sch = tmp.path().join("out.sch");
    fs::write(
        tmp.path().join("subcell.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=subcircuit\nformat=\"@name @pinlist @symname\"\ntemplate=\"name=x1\"}\nV {}\nS {}\nE {}\nB 5 -2.5 -2.5 2.5 2.5 {name=A dir=inout}\n",
    )?;
    // The batch registers the child sheet itself: `exec` loads symbols, not
    // subcircuit sheets, from the library folders.
    let register_child = json!({
        "name": "subcell.sch",
        "text": "v {xschem version=3.4.8 file_version=1.2}\nG {}\nV {}\nS {}\nE {}\nN 0 0 40 0 {lab=SUB}\n",
    })
    .to_string();
    fs::write(
        &top,
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nV {}\nS {}\nE {}\nC {subcell.sym} 100 100 0 0 {name=x1}\n",
    )?;

    let out = Command::new(cli_bin())
        .args([
            "exec",
            &top.to_string_lossy(),
            "--lib",
            &tmp.path().to_string_lossy(),
            "--cmd",
            "lib.register_schematic",
            &register_child,
            "--cmd",
            "hier.descend",
            r#"{"instance":"x1"}"#,
            "--cmd",
            "sch.wire.add",
            r#"{"a":[0,200],"b":[40,200]}"#,
            "-o",
            &out_sch.to_string_lossy(),
            "--json",
        ])
        .output()?;
    assert!(
        out.status.success(),
        "exec failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let written = fs::read_to_string(&out_sch)?;
    assert!(written.contains("subcell.sym"), "the top sheet: {written}");
    assert!(
        !written.contains("lab=SUB"),
        "not the child sheet: {written}"
    );
    let summary: Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(
        summary["unsaved_sheets"],
        json!(["subcell.sch"]),
        "{summary}"
    );
    Ok(())
}

#[test]
fn exec_failing_batch_exits_nonzero_without_writing_output()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("exec_fail")?;
    let should_not_exist = tmp.path().join("should_not_exist.fsch");

    let bad_batch = r#"[
        { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [0.0, 0.0] } }
    ]"#;

    let mut child = Command::new(cli_bin())
        .args([
            "exec",
            "--new",
            "--batch",
            "-",
            "-o",
            &should_not_exist.to_string_lossy(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(bad_batch.as_bytes())?;
    }
    let output = child.wait_with_output()?;
    assert!(!output.status.success());
    assert!(!should_not_exist.exists());
    Ok(())
}

#[test]
fn netlist_verilog_and_split_files_cli() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("verilog_netlist")?;
    let lib_dir = tmp.path().join("lib");
    write_rc_symbol_lib(&lib_dir)?;

    fs::write(
        lib_dir.join("buf_cell.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=subcircuit verilog_stop=true template=\"name=x1 del=10\"}\nV {}\nS {}\nE {}\nB 5 -22.5 -2.5 -17.5 2.5 {name=A dir=in}\nB 5 17.5 -2.5 22.5 2.5 {name=Y dir=out}\n",
    )?;
    fs::write(
        lib_dir.join("buf_cell.sch"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {}\nV {assign #del Y = A;}\nS {}\nE {}\n",
    )?;

    let top_sch = tmp.path().join("chip_top.sch");
    fs::write(
        &top_sch,
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {}\nV {}\nS {}\nE {}\n\
         C {devices/ipin.sym} -20 0 0 0 {name=p1 lab=D[1:0]}\n\
         C {devices/opin.sym} 20 0 0 0 {name=p2 lab=Q[1:0]}\n\
         C {buf_cell.sym} 0 0 0 0 {name=U[1:0] del=25}\n",
    )?;

    let out_v = tmp.path().join("chip_top.v");
    let single = Command::new(cli_bin())
        .args([
            "netlist",
            &top_sch.to_string_lossy(),
            "--lib",
            &lib_dir.to_string_lossy(),
            "--verilog-2001",
            "-o",
            &out_v.to_string_lossy(),
        ])
        .output()?;
    assert!(
        single.status.success(),
        "netlist verilog failed: {}",
        String::from_utf8_lossy(&single.stderr)
    );
    let v_text = fs::read_to_string(&out_v)?;
    assert!(v_text.contains("output wire [1:0] Q,"));
    assert!(v_text.contains("module buf_cell"));

    let split_dir = tmp.path().join("split_out");
    let split = Command::new(cli_bin())
        .args([
            "netlist",
            &top_sch.to_string_lossy(),
            "--lib",
            &lib_dir.to_string_lossy(),
            "--format",
            "verilog",
            "--split-files",
            "-o",
            &split_dir.to_string_lossy(),
        ])
        .output()?;
    assert!(
        split.status.success(),
        "netlist verilog split failed: {}",
        String::from_utf8_lossy(&split.stderr)
    );
    assert!(split_dir.join("chip_top.v").exists());
    assert!(split_dir.join("buf_cell.v").exists());
    Ok(())
}

#[test]
fn netlist_vhdl_and_split_files_cli() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("vhdl_netlist")?;
    let lib_dir = tmp.path().join("lib");
    write_rc_symbol_lib(&lib_dir)?;

    fs::write(
        lib_dir.join("vhdl_buf.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=subcircuit template=\"name=x1\"}\nV {}\nS {}\nE {}\nB 5 -22.5 -2.5 -17.5 2.5 {name=A dir=in}\nB 5 17.5 -2.5 22.5 2.5 {name=Y dir=out}\n",
    )?;
    fs::write(
        lib_dir.join("vhdl_buf.sch"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {Y <= A;}\nK {}\nV {}\nS {}\nE {}\n",
    )?;

    let top_sch = tmp.path().join("vhdl_top.sch");
    fs::write(
        &top_sch,
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {}\nV {}\nS {}\nE {}\n\
         C {devices/ipin.sym} -20 0 0 0 {name=p1 lab=D[1:0]}\n\
         C {devices/opin.sym} 20 0 0 0 {name=p2 lab=Q[1:0]}\n\
         C {vhdl_buf.sym} 0 0 0 0 {name=U[1:0]}\n",
    )?;

    let out_vhdl = tmp.path().join("vhdl_top.vhdl");
    let single = Command::new(cli_bin())
        .args([
            "netlist",
            &top_sch.to_string_lossy(),
            "--lib",
            &lib_dir.to_string_lossy(),
            "-o",
            &out_vhdl.to_string_lossy(),
        ])
        .output()?;
    assert!(
        single.status.success(),
        "netlist vhdl failed: {}",
        String::from_utf8_lossy(&single.stderr)
    );
    let vhdl_text = fs::read_to_string(&out_vhdl)?;
    assert!(vhdl_text.contains("entity vhdl_top is"));
    assert!(vhdl_text.contains("Q : out std_logic_vector (1 downto 0)"));
    assert!(vhdl_text.contains("entity vhdl_buf is"));

    let split_dir = tmp.path().join("split_vhdl");
    let split = Command::new(cli_bin())
        .args([
            "netlist",
            &top_sch.to_string_lossy(),
            "--lib",
            &lib_dir.to_string_lossy(),
            "--format",
            "vhdl",
            "--split-files",
            "-o",
            &split_dir.to_string_lossy(),
        ])
        .output()?;
    assert!(
        split.status.success(),
        "netlist vhdl split failed: {}",
        String::from_utf8_lossy(&split.stderr)
    );
    assert!(split_dir.join("vhdl_top.vhdl").exists());
    assert!(split_dir.join("vhdl_buf.vhdl").exists());
    Ok(())
}

#[test]
fn make_symbol_cli_generates_fsym_sym_and_preserves_existing_props()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("make_symbol")?;
    let lib_dir = tmp.path().join("lib");
    write_rc_symbol_lib(&lib_dir)?;

    let sch_path = tmp.path().join("gain_stage.sch");
    fs::write(
        &sch_path,
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {}\nV {}\nS {}\nE {}\n\
         C {devices/ipin.sym} -40 -20 0 0 {name=p1 lab=INP}\n\
         C {devices/ipin.sym} -40 20 0 0 {name=p2 lab=INM}\n\
         C {devices/opin.sym} 60 0 0 0 {name=p3 lab=OUT}\n\
         C {devices/iopin.sym} 0 -60 0 0 {name=p4 lab=VDD}\n\
         C {devices/iopin.sym} 0 60 0 0 {name=p5 lab=GND}\n",
    )?;

    // 1. Default xschem .sym output from .sch input + power-tb layout.
    let out_sym = tmp.path().join("gain_stage.sym");
    let sym_run = Command::new(cli_bin())
        .args([
            "make-symbol",
            &sch_path.to_string_lossy(),
            "--lib",
            &lib_dir.to_string_lossy(),
            "--layout",
            "power-tb",
            "-o",
            &out_sym.to_string_lossy(),
            "--json",
        ])
        .output()?;
    assert!(
        sym_run.status.success(),
        "make-symbol .sym failed: {}",
        String::from_utf8_lossy(&sym_run.stderr)
    );
    let summary: Value = serde_json::from_slice(&sym_run.stdout)?;
    assert_eq!(summary["format"], json!("xschem"));
    assert_eq!(summary["pin_layout"], json!("power_tb"));
    assert_eq!(summary["pin_count"], json!(5));
    let sym_text = fs::read_to_string(&out_sym)?;
    assert!(sym_text.contains("type=subcircuit"));
    assert!(sym_text.contains("name=VDD"));
    assert!(sym_text.contains("name=GND"));

    // 2. Native .fsym output preserving existing props when regenerating over an existing .fsym.
    let out_fsym = tmp.path().join("gain_stage.fsym");
    fs::write(
        &out_fsym,
        "(ferroschem_sym\n  (version 1)\n  (prop \"type\" \"subcircuit\")\n  (prop \"format\" \"@name @pinlist @symname\")\n  (prop \"template\" \"name=x1 gain=10\")\n  (prop \"note\" \"preserved\")\n)\n",
    )?;
    let fsym_run = Command::new(cli_bin())
        .args([
            "make-symbol",
            &sch_path.to_string_lossy(),
            "--lib",
            &lib_dir.to_string_lossy(),
            "-o",
            &out_fsym.to_string_lossy(),
            "--json",
        ])
        .output()?;
    assert!(
        fsym_run.status.success(),
        "make-symbol .fsym failed: {}",
        String::from_utf8_lossy(&fsym_run.stderr)
    );
    let fsym_summary: Value = serde_json::from_slice(&fsym_run.stdout)?;
    assert_eq!(fsym_summary["format"], json!("native"));
    assert_eq!(fsym_summary["preserved_existing_props"], json!(true));
    let fsym_text = fs::read_to_string(&out_fsym)?;
    assert!(fsym_text.contains("(ferroschem_sym"));
    assert!(fsym_text.contains("\"note\" \"preserved\""));
    Ok(())
}

#[test]
fn erc_cli_reports_clean_and_failing_schematics() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("erc_cli")?;
    let lib_dir = tmp.path().join("lib");
    write_rc_symbol_lib(&lib_dir)?;

    let clean_sch = tmp.path().join("clean.sch");
    fs::write(
        &clean_sch,
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {}\nV {}\nS {}\nE {}\n\
         C {devices/ipin.sym} 0 0 0 0 {name=p1 lab=VIN}\n\
         C {devices/res.sym} 40 30 0 0 {name=R1 value=1k}\n\
         C {devices/opin.sym} 80 60 0 0 {name=p2 lab=VOUT}\n\
         N 0 0 40 0 {}\n\
         N 40 60 80 60 {}\n",
    )?;

    let clean_out = Command::new(cli_bin())
        .args([
            "erc",
            &clean_sch.to_string_lossy(),
            "--lib",
            &lib_dir.to_string_lossy(),
            "--json",
        ])
        .output()?;
    assert!(
        clean_out.status.success(),
        "expected clean ERC to exit 0, stderr: {}",
        String::from_utf8_lossy(&clean_out.stderr)
    );
    let clean_json: Value = serde_json::from_slice(&clean_out.stdout)?;
    assert_eq!(clean_json["error_count"], json!(0));

    let bad_sch = tmp.path().join("bad.sch");
    fs::write(
        &bad_sch,
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {}\nV {}\nS {}\nE {}\n\
         C {devices/res.sym} 0 30 0 0 {name=R1 value=1k}\n\
         C {devices/res.sym} 80 30 0 0 {name=R1 value=2k}\n",
    )?;
    let bad_out = Command::new(cli_bin())
        .args([
            "erc",
            &bad_sch.to_string_lossy(),
            "--lib",
            &lib_dir.to_string_lossy(),
            "--json",
        ])
        .output()?;
    assert!(!bad_out.status.success());
    let bad_json: Value = serde_json::from_slice(&bad_out.stdout)?;
    assert_eq!(bad_json["error_count"], json!(1));
    Ok(())
}

#[test]
fn netlist_cli_resolves_extensionless_and_over_256_symbols()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("many_syms")?;
    let lib_dir = tmp.path().join("lib");
    let sub_dir = lib_dir.join("stdcells");
    fs::create_dir_all(&sub_dir)?;

    let mut sch =
        String::from("v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {}\nV {}\nS {}\nE {}\n");
    for idx in 0..270 {
        let sym_name = format!("cell_{idx:03}.sym");
        fs::write(
            sub_dir.join(&sym_name),
            format!(
                "v {{xschem version=3.4.8 file_version=1.2}}\nG {{}}\nK {{type=primitive format=\"@name @VGND @VPWR cell_{idx:03}\" template=\"name=x1 VGND=GND VPWR=VDD\"}}\nV {{}}\nS {{}}\nE {{}}\n"
            ),
        )?;
        // Reference without `.sym` extension to test extensionless path fallback too.
        sch.push_str(&format!(
            "C {{stdcells/cell_{idx:03}}} {} 0 0 0 {{name=X{idx}}}\n",
            idx * 20
        ));
    }

    let top_sch = tmp.path().join("many.sch");
    fs::write(&top_sch, sch)?;

    let out = Command::new(cli_bin())
        .args([
            "netlist",
            &top_sch.to_string_lossy(),
            "--lib",
            &lib_dir.to_string_lossy(),
            "--json",
        ])
        .output()?;
    assert!(
        out.status.success(),
        "netlist failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json_val: Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(json_val["diagnostics"], json!([]));
    let spice = json_val["spice"]
        .as_str()
        .ok_or("missing spice string in json output")?;
    assert!(spice.contains("X0 GND VDD cell_000"));
    assert!(spice.contains("X269 GND VDD cell_269"));
    Ok(())
}

#[test]
fn netlist_cli_prefers_relative_subcircuit_paths_over_same_dir_basename()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("rel_subckt_path")?;
    let top_dir = tmp.path().join("top_dir");
    let lib_dir = tmp.path().join("lib_dir");
    let sub_dir = lib_dir.join("sub");
    fs::create_dir_all(&top_dir)?;
    fs::create_dir_all(&sub_dir)?;

    fs::write(
        sub_dir.join("tb.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=subcircuit format=\"@name @symname\" template=\"name=x1\"}\nV {}\nS {}\nE {}\n",
    )?;
    fs::write(
        sub_dir.join("tb.sch"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {}\nV {}\nS {}\nE {}\nC {sub/top.sym} 0 0 0 0 {name=xuut}\n",
    )?;
    fs::write(
        sub_dir.join("top.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=subcircuit format=\"@name @symname\" template=\"name=x1\"}\nV {}\nS {}\nE {}\n",
    )?;
    fs::write(
        sub_dir.join("top.sch"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {}\nV {}\nS {}\nE {}\n",
    )?;

    let top_sch = top_dir.join("top.sch");
    fs::write(
        &top_sch,
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {}\nV {}\nS {}\nE {}\nC {sub/tb.sym} 0 0 0 0 {name=xtb}\n",
    )?;

    let out = Command::new(cli_bin())
        .args([
            "netlist",
            &top_sch.to_string_lossy(),
            "--lib",
            &lib_dir.to_string_lossy(),
            "--json",
        ])
        .output()?;
    assert!(
        out.status.success(),
        "netlist failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json_val: Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(json_val["subcircuits"], json!(["tb", "top"]));

    // A bare file name finds its neighbours, and an instance with its own sheet is its own
    // cell: sharing the symbol's name would simulate the wrong circuit.
    let head = "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {}\nV {}\nS {}\nE {}\n";
    fs::write(sub_dir.join("top_b.sch"), head)?;
    fs::write(
        sub_dir.join("two.sch"),
        format!(
            "{head}C {{top.sym}} 0 0 0 0 {{name=x1}}\nC {{top.sym}} 0 90 0 0 {{name=x2 schematic=@symname\\\\_b.sch}}\nC {{top.sym}} 0 180 0 0 {{name=x3 schematic=gone.sch}}\n"
        ),
    )?;
    let out = Command::new(cli_bin())
        .current_dir(&sub_dir)
        .args(["netlist", "two.sch", "--json"])
        .output()?;
    let two: Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(two["subcircuits"], json!(["top", "top_b", "gone"]));
    assert!(two["diagnostics"].to_string().contains("gone.sch"));
    Ok(())
}
