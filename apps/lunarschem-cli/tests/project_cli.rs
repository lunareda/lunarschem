// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for `lunarschem-cli netlist` project config discovery and
//! `--rcfile` / `--project` / `--no-rcfile` / `--strict` flags.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "lunarschem_cli_proj_{prefix}_{}_{}",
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

fn cli_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lunarschem-cli"));
    for var in [
        "PDK_ROOT",
        "PDK",
        "XSCHEM_LIBRARY_PATH",
        "SKYWATER_MODELS",
        "SKYWATER_STDCELLS",
        "GF180MCU_MODELS",
        "IHP_MODELS",
    ] {
        cmd.env_remove(var);
    }
    // An empty home folder, so a PDK installed in this machine's home (found automatically
    // since issue #9) does not leak into the test.
    let home = std::env::temp_dir().join("lunarschem_project_cli_home");
    let _ = std::fs::create_dir_all(&home);
    cmd.env("HOME", &home).env("USERPROFILE", &home);
    cmd
}

#[test]
fn netlist_cli_autodiscovers_xschemrc_and_respects_toml_norcfile_and_strict()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("discover")?;
    let pdk_xschem = dir.path().join("pdk").join("libs.tech").join("xschem");
    let lib_dir = pdk_xschem.join("devices");
    let test_dir = pdk_xschem.join("tests");
    fs::create_dir_all(&lib_dir)?;
    fs::create_dir_all(&test_dir)?;

    fs::write(
        lib_dir.join("code.sym"),
        "v {xschem version=3.4.8}\nK {type=netlist_commands format=\"tcleval(@value)\" template=\"name=TT\"}\n",
    )?;
    fs::write(
        pdk_xschem.join("xschemrc"),
        format!(
            "set XSCHEM_LIBRARY_PATH {}\nset SKYWATER_MODELS /pdk/models_from_rc\n",
            pdk_xschem.display().to_string().replace('\\', "/")
        ),
    )?;

    let sch_path = test_dir.join("tb.sch");
    fs::write(
        &sch_path,
        "v {xschem version=3.4.8}\nC {devices/code.sym} 0 0 0 0 {name=LIB value=\".lib $::SKYWATER_MODELS/sky130.lib.spice tt\"}\n",
    )?;

    // 1. Upward auto-discovery picks up xschemrc (one level up) and resolves XSCHEM_LIBRARY_PATH.
    let out = cli_cmd().arg("netlist").arg(&sch_path).output()?;
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains(".lib /pdk/models_from_rc/sky130.lib.spice tt"),
        "stdout:\n{stdout}"
    );

    // 2. Explicit `--project` lunarschem.toml overlays and overrides xschemrc.
    let toml_path = dir.path().join("override.toml");
    fs::write(
        &toml_path,
        "[pdk.vars]\nSKYWATER_MODELS = \"/override/models\"\n",
    )?;
    let out_toml = cli_cmd()
        .arg("netlist")
        .arg(&sch_path)
        .arg("--rcfile")
        .arg(pdk_xschem.join("xschemrc"))
        .arg("--project")
        .arg(&toml_path)
        .output()?;
    assert!(out_toml.status.success());
    let stdout_toml = String::from_utf8_lossy(&out_toml.stdout);
    assert!(
        stdout_toml.contains(".lib /override/models/sky130.lib.spice tt"),
        "stdout:\n{stdout_toml}"
    );

    // 3. `--no-rcfile` suppresses auto-discovery; `--strict` then fails on missing var.
    let out_strict = cli_cmd()
        .arg("netlist")
        .arg(&sch_path)
        .arg("--lib")
        .arg(&pdk_xschem)
        .arg("--no-rcfile")
        .arg("--strict")
        .output()?;
    assert!(!out_strict.status.success());

    // 4. A start-up file that cannot run must not lock the design, unless the user named it.
    let rc = pdk_xschem.join("xschemrc");
    fs::write(&rc, "no_such_command 1\n")?;
    let found = cli_cmd().arg("netlist").arg(&sch_path).output()?;
    assert!(found.status.success());
    assert!(String::from_utf8_lossy(&found.stderr).contains("no_such_command"));
    let named = cli_cmd()
        .arg("netlist")
        .arg(&sch_path)
        .arg("--rcfile")
        .arg(&rc)
        .output()?;
    assert!(!named.status.success());
    Ok(())
}

/// `$PDK` used to go before the workspace's PDK, so a design ran with another process's models and
/// nothing said so.
#[test]
fn the_pdk_of_the_workspace_goes_before_the_variable() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("two_pdks")?;
    let pdks = dir.path().join("pdks");
    for pdk in ["sky130A", "sky130B"] {
        fs::create_dir_all(pdks.join(pdk).join("libs.tech/ngspice"))?;
    }
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws)?;
    fs::write(
        ws.join("code.sym"),
        "v {xschem version=3.4.8}\nK {type=netlist_commands format=\"tcleval(@value)\" template=\"name=TT\"}\n",
    )?;
    fs::write(
        ws.join("tb.sch"),
        "v {xschem version=3.4.8}\nC {code.sym} 0 0 0 0 {name=LIB value=\".lib $::SKYWATER_MODELS/a.lib tt\"}\n",
    )?;
    let settings = ws.join("lunarschem.toml");
    let models = |args: &[&str]| -> Result<String, Box<dyn std::error::Error>> {
        let out = cli_cmd()
            .env("PDK_ROOT", &pdks)
            .env("PDK", "sky130B")
            .arg("netlist")
            .arg(ws.join("tb.sch"))
            .args(args)
            .output()?;
        let text = String::from_utf8(out.stdout)?.replace('\\', "/");
        let line = text.lines().find(|l| l.starts_with(".lib"));
        Ok(line.ok_or("no .lib line")?.to_owned())
    };
    assert!(models(&[])?.contains("/sky130B/libs.tech/ngspice/"));

    fs::write(&settings, "[pdk]\nname = \"sky130A\"\n")?;
    assert!(models(&[])?.contains("/sky130A/libs.tech/ngspice/"));
    let file = settings.display().to_string();
    assert!(models(&["--project", &file])?.contains("/sky130A/libs.tech/ngspice/"));

    // LVS used to compare `--pdk` with the variable, and refuse the workspace's own.
    let lvs = cli_cmd()
        .env("PDK_ROOT", &pdks)
        .env("PDK", "sky130B")
        .args(["lvs", "none.gds", "--pdk", "sky130A"])
        .arg(ws.join("tb.sch"))
        .output()?;
    assert!(!String::from_utf8_lossy(&lvs.stderr).contains("differ"));

    // An `xschemrc` beside the workspace file is read for the same PDK.
    fs::write(
        ws.join("xschemrc"),
        "set SKYWATER_MODELS $env(PDK_ROOT)/$PDK/libs.tech/combined\n",
    )?;
    assert!(models(&[])?.contains("/sky130A/libs.tech/combined/"));
    Ok(())
}

/// Some PDKs compute the type of a cell and keep its sheet in `sch/` beside `sym/`. Without both,
/// the netlist calls a cell that it never defines.
#[test]
fn a_cell_with_a_computed_type_and_its_sheet_in_another_folder_is_defined()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cells")?;
    let symbols = dir.path().join("cells").join("sym").join("xschem");
    let sheets = dir.path().join("cells").join("sch").join("xschem");
    let design = dir.path().join("design");
    for folder in [&symbols, &sheets, &design] {
        fs::create_dir_all(folder)?;
    }
    fs::write(
        symbols.join("inv.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nK {type=\"tcleval([symtype])\" format=\"@name @pinlist @symname\" template=\"name=x1\"}\n",
    )?;
    fs::write(
        sheets.join("inv.sch"),
        "v {xschem version=3.4.8 file_version=1.2}\n",
    )?;
    let rc = dir.path().join("rc");
    fs::write(
        &rc,
        format!(
            "append XSCHEM_LIBRARY_PATH :{}\nproc symtype {{}} {{ return subcircuit }}\n",
            symbols.display().to_string().replace('\\', "/")
        ),
    )?;
    let sheet = design.join("top.sch");
    fs::write(
        &sheet,
        "v {xschem version=3.4.8 file_version=1.2}\nC {inv.sym} 0 0 0 0 {name=x1}\n",
    )?;
    let run = || {
        cli_cmd()
            .arg("netlist")
            .arg(&sheet)
            .arg("--rcfile")
            .arg(&rc)
            .output()
    };
    let out = run()?;
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains(".subckt inv"), "{text}");

    // A sheet that is really missing is reported.
    fs::remove_file(sheets.join("inv.sch"))?;
    assert!(String::from_utf8_lossy(&run()?.stderr).contains("inv.sym"));
    Ok(())
}

#[test]
fn the_pack_that_the_app_downloaded_is_found_and_a_missing_symbol_is_an_error()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("app_pack")?;
    // Where the desktop app keeps its preferences: `$XDG_CONFIG_HOME`, or `%APPDATA%` on Windows.
    let config = dir.path().join("config");
    let sheet = dir.path().join("n.sch");
    fs::write(
        &sheet,
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {}\nV {}\nS {}\nE {}\n\
         C {sky130_fd_pr/nfet_01v8.sym} 0 0 0 0 {name=M1 spiceprefix=X}\n",
    )?;
    let netlist = || {
        let mut cmd = cli_cmd();
        cmd.env("XDG_CONFIG_HOME", &config).env("APPDATA", &config);
        cmd.arg("netlist").arg(&sheet).output()
    };

    let without = netlist()?;
    let said = String::from_utf8_lossy(&without.stderr).into_owned();
    assert!(!without.status.success(), "{said}");
    assert!(
        said.contains("M1 (`sky130_fd_pr/nfet_01v8.sym`) is not in the netlist"),
        "{said}"
    );

    let parts = config.join("lunarschem/pdks/sky130-core/sky130A/libs.tech/xschem/sky130_fd_pr");
    fs::create_dir_all(&parts)?;
    fs::write(
        parts.join("nfet_01v8.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=nmos\n\
         format=\"@spiceprefix@name @pinlist from_the_pack\"}\nV {}\nS {}\nE {}\n\
         B 5 -2.5 -2.5 2.5 2.5 {name=D dir=inout}\n",
    )?;
    let with = netlist()?;
    let text = String::from_utf8_lossy(&with.stdout).into_owned();
    assert!(
        with.status.success(),
        "{}",
        String::from_utf8_lossy(&with.stderr)
    );
    assert!(text.contains("from_the_pack"), "{text}");
    Ok(())
}
