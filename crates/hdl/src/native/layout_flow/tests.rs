// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::Ordering;

use super::*;
use crate::native::skip_live_check;
use crate::{Clock, HdlFile, HdlRequest, Simulator};

fn request(out_dir: &Path) -> LayoutRequest {
    let mut design = HdlRequest::new(Simulator::Verilator);
    design.files.push(HdlFile {
        path: "counter.v".to_owned(),
        text: include_str!("../../../tests/fixtures/counter.v").to_owned(),
    });
    design.sources.push("counter.v".to_owned());
    design.top = Some("counter".to_owned());
    let root = lunarschem_toolpaths::resolve(Tool::PdkRoot).map(|r| r.path);
    LayoutRequest {
        design,
        pdk: "sky130A".to_owned(),
        pdk_root: root.unwrap_or_default().to_string_lossy().into_owned(),
        cell_library: None,
        clock: Clock {
            port: Some("clk".to_owned()),
            period_ns: 10.0,
        },
        utilization: None,
        die_um: None,
        options: BTreeMap::new(),
        out_dir: out_dir.to_string_lossy().into_owned(),
        container: None,
    }
}

fn scratch(name: &str) -> Result<PathBuf, HdlError> {
    let dir = std::env::temp_dir().join(format!("lunarschem_{name}_{}", std::process::id()));
    fs::create_dir_all(&dir).map_err(failed("make a test folder"))?;
    Ok(dir)
}

#[test]
fn packed_timing_files_are_found_in_a_pdks_settings() {
    let settings = r#"
        if { ![info exist ::env(STD_CELL_LIBRARY)] } {
            set ::env(STD_CELL_LIBRARY) cells_hd
        }
        dict set ::env(CELL_LIBS) *_tt_025C_1v80 "\
            $::env(PDK_ROOT)/$::env(PDK)/lib/$::env(STD_CELL_LIBRARY)__tt.lib.gz\
        "
        dict set ::env(CELL_LIBS) "*_ss_100C_1v60" "/ss.lib.gz"
        dict set ::env(CELL_LIBS) $_pat "$_hvlib"
        dict set ::env(PAD_LIBS) *_tt "/pads.lib"
    "#;
    let library = default_library(settings);
    assert_eq!(library.as_deref(), Some("cells_hd"));
    let mut request = request(Path::new("/out"));
    "/pdks".clone_into(&mut request.pdk_root);
    let found = timing_files(settings, &request, "cells_hd");
    let want = vec!["/pdks/sky130A/lib/cells_hd__tt.lib.gz".to_owned()];
    let slow = ("*_ss_100C_1v60".to_owned(), vec!["/ss.lib.gz".to_owned()]);
    let usual = ("*_tt_025C_1v80".to_owned(), want);
    assert_eq!(found, BTreeMap::from([slow, usual]));
}

/// A new run writes the layout again; what the user drew in the last one must not be lost.
#[test]
fn a_layout_that_was_edited_is_kept() -> Result<(), HdlError> {
    let out = scratch("edited")?;
    let write = |name: &str, bytes: &[u8]| {
        fs::write(out.join(name), bytes).map_err(failed("write a test file"))
    };
    let report = LayoutReport {
        gds_sha256: Some(sha256_hex(b"made")),
        ..LayoutReport::default()
    };
    write(REPORT, serde_json::json!(report).to_string().as_bytes())?;
    write("top.gds", b"made")?;
    keep_edited(&out, "top")?;
    assert!(out.join("top.gds").exists(), "not edited: it is replaced");
    write("top.gds", b"made and edited")?;
    keep_edited(&out, "top")?;
    let kept = fs::read(out.join("top.edited-1.gds")).map_err(failed("read the kept layout"))?;
    assert_eq!(kept, b"made and edited");
    let _ = fs::remove_dir_all(&out);
    Ok(())
}

/// Takes about a minute, so it runs only where the tools must be there.
#[test]
fn live_counter_becomes_a_clean_layout() -> Result<(), HdlError> {
    if std::env::var_os("LUNARSCHEM_LAYOUT_FLOW").is_none() {
        eprintln!("SKIPPED, not passed: set LUNARSCHEM_LAYOUT_FLOW=1 to make a layout");
        return Ok(());
    }
    if let Err(e) = find_layout_tools(None) {
        return skip_live_check(&e.to_string(), true);
    }
    let out = scratch("flow")?;
    let cancel = AtomicBool::new(false);
    let report = run_layout(&request(&out), &cancel)?;
    assert!(report.ok, "{report:?}");
    assert!(out.join("counter.gds").is_file());
    assert_eq!(read_layout_report(&out), Some(report));

    // A stop ends the container too, and the last layout stays.
    std::thread::scope(|scope| {
        let stopped = scope.spawn(|| run_layout(&request(&out), &cancel));
        std::thread::sleep(Duration::from_secs(12));
        cancel.store(true, Ordering::SeqCst);
        stopped.join().map_or(Ok(()), |result| {
            result.map(|report| assert!(report.stop.is_some() && !report.ok))
        })
    })?;
    let work = lunarschem_files::real_path(work_dir(&out.to_string_lossy()))
        .map_err(failed("find the run"))?;
    let listed = Command::new(crate::native::program(Tool::Docker))
        .args(["ps", "--quiet", "--filter"])
        .arg(format!("volume={}", work.display()))
        .output()
        .map_err(failed("list containers"))?;
    assert!(listed.stdout.is_empty(), "the container still runs");
    assert!(out.join("counter.gds").is_file());
    let _ = fs::remove_dir_all(&out);
    Ok(())
}

#[test]
fn a_name_can_hold_what_is_no_number() {
    let text = r#"{"path": "/x/NaN\"/Infinity", "wns": NaN, "slack": [-Infinity, Infinity]}"#;
    let want = r#"{"path": "/x/NaN\"/Infinity", "wns": null, "slack": [null, null]}"#;
    assert_eq!(without_special_numbers(text), want);
}

#[test]
fn the_folder_of_a_found_program_goes_to_the_end_of_the_path() -> Result<(), HdlError> {
    let join = |dirs: &[&Path]| {
        std::env::join_paths(dirs).map_err(|e| HdlError::Run(format!("cannot join: {e}")))
    };
    let root = std::env::temp_dir();
    let (usual, extra) = (root.join("usual"), root.join("extra"));
    let short = join(&[&usual])?;
    let docker = [extra.join("docker")];
    let both = join(&[&usual, &extra])?;
    assert_eq!(path_with(&short, &docker), Some(both.clone()));
    // Nothing to add: the folder is there, or the program was named without one.
    assert_eq!(path_with(&both, &docker), None);
    assert_eq!(path_with(&short, &[PathBuf::from("docker")]), None);
    Ok(())
}

/// LibreLane looks for the container program as this script does. An app opened from the Finder has
/// a `PATH` without it.
#[cfg(unix)]
#[test]
fn a_container_program_outside_the_path_is_found() -> Result<(), HdlError> {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = scratch("engine")?;
    let program = |name: &str, text: &str| -> Result<PathBuf, HdlError> {
        let path = dir.join(name);
        fs::write(&path, text).map_err(failed("write a script"))?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            .map_err(failed("make a script a program"))?;
        Ok(path)
    };
    let docker = program("docker", "#!/bin/sh\necho engine\n")?;
    let librelane = program("librelane", "#!/bin/sh\nexec docker\n")?;
    let short = OsStr::new("/usr/bin:/bin");
    let cancel = AtomicBool::new(false);
    let start = |path: OsString| -> Result<(Option<i32>, String), HdlError> {
        let limits = Limits {
            deadline: Instant::now() + Duration::from_secs(20),
            timeout_ms: 20_000,
            cancel: &cancel,
            dump_cap: None,
            env: vec![("PATH".into(), path)],
        };
        let mut log = String::new();
        let step = run_step("test", &librelane, &[], &dir, &limits, &mut log, 10_000)?;
        Ok((step.code, log))
    };
    let path = path_with(short, &[docker]).unwrap_or_default();
    let (code, log) = start(path)?;
    assert_eq!(code, Some(0), "{log}");
    assert!(log.contains("engine"), "{log}");
    fs::remove_dir_all(&dir).map_err(failed("remove the test folder"))
}

#[test]
fn a_python_error_is_told_without_its_code() {
    let log = "$ librelane\nTraceback (most recent call last):\n  File \"cli.py\", line 1, in run\n    \
               start(\n    ^^^^^^\n    )\n    ^\nValueError: no such design\n";
    assert_eq!(last_words(log), ["ValueError: no such design"]);
    let engine =
        format!("Traceback (most recent call last):\n  code\nFileNotFoundError: {NO_ENGINE}.\n");
    let words = last_words(&engine);
    assert_eq!(words.len(), 1);
    assert!(words[0].contains("Docker or Podman"), "{words:?}");
    // Other programs' last lines stay as they are.
    assert_eq!(last_words("one\n\n  two\n"), ["one", "two"]);
}

#[test]
fn runs_of_two_projects_do_not_share_a_folder() -> Result<(), HdlError> {
    let here = std::env::current_dir().map_err(failed("find the current folder"))?;
    let full = here.join("layout/top");
    assert_eq!(work_dir("./layout/top"), work_dir(&full.to_string_lossy()));
    let other = here.join("other/layout/top");
    assert_ne!(work_dir("./layout/top"), work_dir(&other.to_string_lossy()));
    Ok(())
}
