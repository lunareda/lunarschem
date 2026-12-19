// SPDX-License-Identifier: GPL-3.0-or-later
//! The workspace commands end to end: `new`, `config set`, `check` with its exit code,
//! `init` converting an `xschemrc`, and `test` against limits when ngspice is installed.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Result<Self, std::io::Error> {
        let dir = std::env::temp_dir().join(format!("ferroschem_ws_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(dir: &Path, args: &[&str]) -> Result<Output, std::io::Error> {
    Command::new(env!("CARGO_BIN_EXE_ferroschem-cli"))
        .current_dir(dir)
        .args(args)
        // Discovery stops at the home folder, so it must not be the test folder.
        .env("HOME", std::env::temp_dir().join("ferroschem_ws_home"))
        .output()
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn new_config_and_check_report_mistakes_with_exit_codes() -> TestResult {
    let tmp = TempDir::new("new")?;
    let out = cli(&tmp.0, &["new", "amp", "--no-git", "--pdk", "sky130A"])?;
    assert!(out.status.success(), "{}", text(&out));
    let ws = tmp.0.join("amp");
    assert!(ws.join("ferroschem.toml").is_file());
    assert!(fs::read_to_string(ws.join(".gitignore"))?.contains("ferroschem.local.toml"));

    let ok = cli(&ws, &["check"])?;
    assert!(ok.status.success(), "{}", text(&ok));

    // A new document made in the workspace finds the cells in its library folders: wiring to
    // a pin needs the symbol loaded.
    fs::write(
        ws.join("designs/cell.sym"),
        "v {xschem version=3.4.5 file_version=1.2}\nK {type=subcircuit format=\"@name @pinlist @symname\" template=\"name=x1\"}\nB 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n",
    )?;
    let placed = cli(
        &ws,
        &[
            "exec",
            "--new",
            "--cmd",
            "sch.instance.place",
            r#"{"symbol":"cell.sym","name":"x1","pos":[0,0]}"#,
            "--cmd",
            "sch.wire.add",
            r#"{"a":"x1:p","b":[100,0]}"#,
        ],
    )?;
    assert!(placed.status.success(), "{}", text(&placed));

    // A local tool path that does not exist fails the check, naming the local file.
    let set = cli(
        &ws,
        &[
            "config",
            "set",
            "--local",
            "tools.ngspice",
            "/nowhere/ngspice",
        ],
    )?;
    assert!(set.status.success(), "{}", text(&set));
    let bad = cli(&ws, &["check", "--json"])?;
    assert!(!bad.status.success());
    let report: serde_json::Value = serde_json::from_slice(&bad.stdout)?;
    assert_eq!(report["errors"], 1);
    assert!(
        report["issues"][0]["file"]
            .as_str()
            .is_some_and(|f| f.ends_with("ferroschem.local.toml"))
    );

    // Secrets are refused, and the TOML edit keeps the file's comments.
    let secret = cli(&ws, &["config", "set", "ai.api_key", "abc"])?;
    assert!(!secret.status.success());
    let shared = fs::read_to_string(ws.join("ferroschem.toml"))?;
    assert!(shared.contains("# FerroSchem workspace settings") && !shared.contains("abc"));
    Ok(())
}

#[test]
fn init_converts_xschemrc_with_paths_relative_to_the_workspace() -> TestResult {
    let tmp = TempDir::new("init")?;
    fs::create_dir_all(tmp.0.join("syms"))?;
    let root = fs::canonicalize(&tmp.0)?;
    fs::write(
        tmp.0.join("xschemrc"),
        format!(
            "set XSCHEM_LIBRARY_PATH {{}}\nappend XSCHEM_LIBRARY_PATH :{}/syms\nset SKYWATER_MODELS /pdk/models\n",
            root.display()
        ),
    )?;
    let out = cli(&tmp.0, &["init", "--yaml"])?;
    assert!(out.status.success(), "{}", text(&out));
    let yaml = fs::read_to_string(tmp.0.join("ferroschem.yaml"))?;
    assert!(yaml.starts_with("workspace:"), "{yaml}");
    assert!(
        yaml.contains("- syms") && yaml.contains("SKYWATER_MODELS"),
        "{yaml}"
    );
    let get = cli(&tmp.0, &["config", "get", "pdk.vars.SKYWATER_MODELS"])?;
    assert_eq!(String::from_utf8_lossy(&get.stdout).trim(), "/pdk/models");
    Ok(())
}

#[test]
fn test_command_checks_limits_at_each_corner() -> TestResult {
    if Command::new("ngspice").arg("-v").output().is_err() {
        eprintln!("ngspice is not installed; skipping");
        return Ok(());
    }
    let tmp = TempDir::new("test")?;
    fs::write(
        tmp.0.join("div.spice"),
        "* divider\nV1 in 0 DC 1.8\nR1 in out 1k\nR2 out 0 1k\n.end\n",
    )?;
    fs::write(
        tmp.0.join("ferroschem.toml"),
        "[corners.cold]\ntemperature = -40\n[corners.hot]\ntemperature = 125\n\n\
         [testbenches.half]\nfile = \"div.spice\"\nanalysis = \"op\"\ncorners = [\"cold\", \"hot\"]\n\
         limits = { \"v(out)\" = { min = \"850m\", max = 0.95 } }\n\n\
         [testbenches.low]\nfile = \"div.spice\"\nanalysis = \"op\"\nlimits = { \"v(out)\" = { max = 0.5 } }\n",
    )?;
    let out = cli(&tmp.0, &["test", "--json"])?;
    assert!(!out.status.success(), "the `low` limit must fail");
    let report: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(report["passed"], 1);
    assert_eq!(report["failed"], 1);
    let half = cli(&tmp.0, &["test", "half"])?;
    assert!(half.status.success(), "{}", text(&half));
    assert!(text(&half).contains("[hot]"), "{}", text(&half));
    Ok(())
}
