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
        let dir = std::env::temp_dir().join(format!("lunarschem_ws_{name}_{}", std::process::id()));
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
    Command::new(env!("CARGO_BIN_EXE_lunarschem-cli"))
        .current_dir(dir)
        .args(args)
        // Discovery stops at the home folder, so it must not be the test folder.
        .env("HOME", std::env::temp_dir().join("lunarschem_ws_home"))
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
    assert!(ws.join("lunarschem.toml").is_file());
    assert!(fs::read_to_string(ws.join(".gitignore"))?.contains("lunarschem.local.toml"));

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
            .is_some_and(|f| f.ends_with("lunarschem.local.toml"))
    );

    // A name that is no setting used to be written, and nothing said that it does nothing.
    let typo = cli(&ws, &["config", "set", "pdk.nam", "sky130A"])?;
    assert!(!typo.status.success(), "{}", text(&typo));
    let file = ws.join("lunarschem.toml");
    let before = fs::read_to_string(&file)?;
    fs::write(&file, format!("{before}\n[pdq]\nname = \"x\"\n"))?;
    assert!(text(&cli(&ws, &["check"])?).contains("`pdq`"));
    fs::write(&file, before)?;

    // `lib` finds the symbols in the workspace's own library folder.
    let found = cli(&ws, &["lib", "list", "--kind", "project"])?;
    assert!(text(&found).contains("cell.sym"), "{}", text(&found));

    // Secrets are refused, and the TOML edit keeps the file's comments.
    let secret = cli(&ws, &["config", "set", "ai.api_key", "abc"])?;
    assert!(!secret.status.success());
    let shared = fs::read_to_string(ws.join("lunarschem.toml"))?;
    assert!(shared.contains("# LunarSchem workspace settings") && !shared.contains("abc"));
    Ok(())
}

#[test]
fn init_converts_xschemrc_with_paths_relative_to_the_workspace() -> TestResult {
    let tmp = TempDir::new("init")?;
    fs::create_dir_all(tmp.0.join("syms"))?;
    let root = lunarschem_files::real_path(&tmp.0)?;
    fs::write(
        tmp.0.join("xschemrc"),
        format!(
            "set XSCHEM_LIBRARY_PATH {{}}\nappend XSCHEM_LIBRARY_PATH :{}/syms\nset SKYWATER_MODELS /pdk/models\n",
            root.display().to_string().replace('\\', "/")
        ),
    )?;
    let out = cli(&tmp.0, &["init", "--yaml"])?;
    assert!(out.status.success(), "{}", text(&out));
    let yaml = fs::read_to_string(tmp.0.join("lunarschem.yaml"))?;
    assert!(yaml.starts_with("workspace:"), "{yaml}");
    assert!(
        yaml.contains("- syms") && yaml.contains("SKYWATER_MODELS"),
        "{yaml}"
    );
    let get = cli(&tmp.0, &["config", "get", "pdk.vars.SKYWATER_MODELS"])?;
    assert_eq!(String::from_utf8_lossy(&get.stdout).trim(), "/pdk/models");

    // Named from outside, a folder whose start-up file reads its own path got one that starts at the
    // folder the command ran in.
    fs::create_dir_all(tmp.0.join("old/syms"))?;
    fs::write(
        tmp.0.join("old/xschemrc"),
        "set XSCHEM_LIBRARY_PATH [file dirname [info script]]/syms\n",
    )?;
    assert!(cli(&tmp.0, &["init", "old"])?.status.success());
    let check = cli(&tmp.0, &["check", "--workspace", "old"])?;
    assert!(check.status.success(), "{}", text(&check));
    Ok(())
}

#[test]
fn asking_for_help_is_no_error() -> TestResult {
    let here = std::env::temp_dir();
    for command in ["sim", "drc", "hdl", "check"] {
        let out = cli(&here, &[command, "--help"])?;
        assert!(out.status.success(), "{}", text(&out));
        assert!(text(&out).contains(&format!("lunarschem-cli {command}")));
    }
    assert!(text(&cli(&here, &["--version"])?).contains(env!("CARGO_PKG_VERSION")));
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
        tmp.0.join("lunarschem.toml"),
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

    // Issue 31: a run at its time limit says how to raise it, and `test` takes that flag.
    fs::write(
        tmp.0.join("long.spice"),
        "* long\nV1 in 0 SIN(0 1 1meg)\nR1 in out 1k\nC1 out 0 1p\n.tran 1n 1 0.999999 1n\n.end\n",
    )?;
    fs::write(
        tmp.0.join("lunarschem.toml"),
        "[testbenches.long]\nfile = \"long.spice\"\nlimits = { \"v(out)\" = { max = 2 } }\n",
    )?;
    let long = cli(&tmp.0, &["test", "--timeout", "1"])?;
    assert!(!long.status.success());
    assert!(text(&long).contains("--timeout"), "{}", text(&long));

    // `sim --corner <name>` runs the workspace's corner of that name, not the nominal circuit.
    fs::write(
        tmp.0.join("sup.spice"),
        "* supply\n.param supply=1\nV1 in 0 DC {supply}\nR1 in 0 1k\n.end\n",
    )?;
    fs::write(
        tmp.0.join("lunarschem.toml"),
        "[corners.high]\nsupply = 2\n",
    )?;
    let high = cli(
        &tmp.0,
        &[
            "sim",
            "sup.spice",
            "--op",
            "--corner",
            "high",
            "--measure",
            "v(in)",
            "--json",
        ],
    )?;
    let report: serde_json::Value = serde_json::from_slice(&high.stdout)?;
    assert_eq!(report["measurements"][0]["stats"]["max"], 2.0, "{report}");
    let unknown = cli(&tmp.0, &["sim", "sup.spice", "--op", "--corner", "hgih"])?;
    assert!(!unknown.status.success() && text(&unknown).contains("high"));
    Ok(())
}

#[test]
fn a_simulation_that_ngspice_breaks_off_is_no_success() -> TestResult {
    // The results until then load, and a limit on them used to pass.
    if Command::new("ngspice").arg("-v").output().is_err() {
        eprintln!("ngspice is not installed; skipping");
        return Ok(());
    }
    let tmp = TempDir::new("broken")?;
    // The voltage grows without end just before 20 ns.
    let circuit = "C1 x 0 1n ic=1\nB1 0 x I = 0.05*V(x)*V(x)\nR1 x 0 1g\n.tran 0.1n 100n uic\n";
    fs::write(tmp.0.join("grow.spice"), format!("* grow\n{circuit}.end\n"))?;
    // With a `.meas` the deck runs another way, and ngspice ends without an error code.
    let meas = ".meas tran early FIND v(x) AT=1n\n";
    fs::write(
        tmp.0.join("meas.spice"),
        format!("* grow\n{circuit}{meas}.end\n"),
    )?;
    // No operating point: not one result.
    fs::write(
        tmp.0.join("none.spice"),
        "* none\nV1 a 0 1\nV2 a 0 2\n.tran 1n 10n\n.meas tran m FIND v(a) AT=1n\n.end\n",
    )?;
    fs::write(
        tmp.0.join("lunarschem.toml"),
        "[testbenches.grow]\nfile = \"grow.spice\"\nlimits = { \"v(x)\" = { min = 0 } }\n\n\
         [testbenches.meas]\nfile = \"meas.spice\"\nlimits = { \"early\" = { min = 0 } }\n",
    )?;
    let test = cli(&tmp.0, &["test"])?;
    assert!(!test.status.success(), "{}", text(&test));
    assert!(
        text(&test).contains("0 passed, 2 failed"),
        "{}",
        text(&test)
    );
    assert!(
        text(&test).contains("Timestep too small"),
        "{}",
        text(&test)
    );

    let sim = cli(&tmp.0, &["sim", "grow.spice", "--raw-out", "part.raw"])?;
    assert!(!sim.status.success(), "{}", text(&sim));
    assert!(text(&sim).contains("before its end"), "{}", text(&sim));
    assert!(
        tmp.0.join("part.raw").is_file(),
        "the part that ran is kept"
    );

    let none = cli(&tmp.0, &["sim", "none.spice"])?;
    assert!(!none.status.success(), "{}", text(&none));
    assert!(text(&none).contains("gave no results"), "{}", text(&none));
    Ok(())
}

#[test]
fn test_command_checks_the_decks_own_meas_results() -> TestResult {
    // ngspice skips `.meas` when `-r` names the raw file, so a limit on a `.meas` name
    // used to fail with "signal not found" however the circuit did.
    if Command::new("ngspice").arg("-v").output().is_err() {
        eprintln!("ngspice is not installed; skipping");
        return Ok(());
    }
    let tmp = TempDir::new("meas")?;
    fs::write(
        tmp.0.join("rc.spice"),
        "* rc step\n.param rval=1k\nV1 in 0 PULSE(0 1 0 1n 1n 1u 2u)\nR1 in out {rval}\nC1 out 0 1n\n\
         .tran 10n 3u\n.meas tran vmax MAX v(out)\n.meas tran twice param='vmax*2'\n\
         .meas tran t60 TRIG v(out) VAL=0.1 RISE=1 TARG v(out) VAL=0.6 RISE=1\n.end\n",
    )?;
    fs::write(
        tmp.0.join("lunarschem.toml"),
        "[corners.slow]\ntemperature = 27\nvars = { rval = \"2k\" }\n\
         [corners.fast]\ntemperature = 27\nvars = { rval = \"1k\" }\n\n\
         [testbenches.rc]\nfile = \"rc.spice\"\ncorners = [\"slow\", \"fast\"]\n\
         limits = { \"VMAX\" = { min = 0.4, max = 0.9 }, \"twice\" = { min = 1.0 }, \"v(out)\" = { max = 1.01 } }\n\n\
         [testbenches.rise]\nfile = \"rc.spice\"\ncorners = [\"slow\"]\nlimits = { \"t60\" = { max = \"5u\" } }\n",
    )?;
    let rc = cli(&tmp.0, &["test", "rc", "--json"])?;
    assert!(rc.status.success(), "{}", text(&rc));
    let report: serde_json::Value = serde_json::from_slice(&rc.stdout)?;
    let checks = report["results"][0]["checks"]
        .as_array()
        .ok_or("no checks")?;
    let vmax: Vec<f64> = checks
        .iter()
        .filter(|c| c["signal"] == "VMAX")
        .filter_map(|c| c["value"].as_f64())
        .collect();
    assert_eq!(vmax.len(), 2, "one value per corner: {report}");
    assert!(vmax.iter().all(|v| (0.5..0.75).contains(v)), "{vmax:?}");
    assert!(
        (vmax[0] - vmax[1]).abs() > 0.1,
        "each corner's own value: {vmax:?}"
    );

    // At the slow corner the output never reaches 0.6 V: the failed measurement fails.
    let rise = cli(&tmp.0, &["test", "rise"])?;
    assert!(!rise.status.success(), "{}", text(&rise));
    assert!(
        text(&rise).contains("t60 [slow]: failed"),
        "{}",
        text(&rise)
    );
    Ok(())
}

#[test]
fn a_corner_given_with_a_temperature_keeps_the_models_of_the_workspace() -> TestResult {
    // `--corner ss_hot:50` used to drop the workspace's section and run the schematic's own.
    let tmp = TempDir::new("corner")?;
    fs::write(
        tmp.0.join("m.lib"),
        ".lib tt\n.param rval=1k\n.endl\n.lib ss\n.param rval=2k\n.endl\n",
    )?;
    fs::write(
        tmp.0.join("r.spice"),
        "* r\n.lib \"m.lib\" tt\nV1 a 0 1\nR1 a 0 {rval}\n.op\n.end\n",
    )?;
    fs::write(
        tmp.0.join("lunarschem.toml"),
        "[corners.ss_hot]\nlib = \"ss\"\ntemperature = 125\n",
    )?;
    // The deck is written before ngspice is started, so the test needs no simulator.
    let deck = |corner: &str| -> Result<String, Box<dyn std::error::Error>> {
        let args = ["sim", "r.spice", "--corner", corner, "--deck-out", "d.cir"];
        cli(&tmp.0, &args)?;
        Ok(fs::read_to_string(tmp.0.join("d.cir"))?)
    };
    let hot = deck("ss_hot:50")?;
    assert!(
        hot.contains("\"m.lib\" ss") && hot.contains(".temp 50"),
        "{hot}"
    );
    assert!(deck("ss_hot:50:tt")?.contains("\"m.lib\" tt"));
    Ok(())
}

/// `--cells` listed the cells only with `--json`.
#[test]
fn layout_inspect_lists_the_cells() -> TestResult {
    let tmp = TempDir::new("cells")?;
    let head = "magic\ntech none\ntimestamp 1\n<< metal1 >>\nrect 0 0 10 10\n";
    let placed = "use leaf  leaf_0\ntimestamp 1\ntransform 1 0 20 0 1 0\nbox 0 0 10 10\n";
    fs::write(tmp.0.join("leaf.mag"), format!("{head}<< end >>\n"))?;
    fs::write(tmp.0.join("top.mag"), format!("{head}{placed}<< end >>\n"))?;
    let listed = text(&cli(&tmp.0, &["layout", "inspect", "top.mag", "--cells"])?);
    let plain = text(&cli(&tmp.0, &["layout", "inspect", "top.mag"])?);
    assert!(
        listed.contains("leaf") && !plain.contains("leaf"),
        "{listed}"
    );
    Ok(())
}
