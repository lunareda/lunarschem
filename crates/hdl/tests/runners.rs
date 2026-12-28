// SPDX-License-Identifier: GPL-3.0-or-later
//! Digital runs with the simulators on this machine. Each test skips a simulator that is not
//! installed, so the suite passes without them, as the live ngspice tests do.
#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use lunarschem_hdl::native::{
    GhdlBackend, IcarusBackend, VerilatorBackend, collect_project_files, format_source,
    skip_live_check,
};
use lunarschem_hdl::{
    DumpFormat, HdlBackend, HdlError, HdlFile, HdlRequest, Severity, Simulator,
    check_untrusted_code, glob_match,
};

const COUNTER_V: &str = include_str!("fixtures/counter.v");
const TB_V: &str = include_str!("fixtures/tb_counter.v");
const COUNTER_VHD: &str = include_str!("fixtures/counter.vhd");
const TB_VHD: &str = include_str!("fixtures/tb_counter.vhd");

fn scratch(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("lunarschem-hdl-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// The backends whose program answers, each with a private cache folder.
fn available(cache: &std::path::Path) -> Result<Vec<Box<dyn HdlBackend>>, HdlError> {
    let all: Vec<Box<dyn HdlBackend>> = vec![
        Box::new(IcarusBackend {
            cache: Some(cache.join("icarus")),
            ..IcarusBackend::default()
        }),
        Box::new(VerilatorBackend {
            cache: Some(cache.join("verilator")),
            ..VerilatorBackend::default()
        }),
        Box::new(GhdlBackend::default()),
    ];
    let mut found = Vec::new();
    for backend in all {
        match backend.version() {
            Ok(_) => found.push(backend),
            Err(e) => {
                skip_live_check(
                    &format!("{} cannot run: {e}", backend.simulator().id()),
                    false,
                )?;
            }
        }
    }
    Ok(found)
}

fn file(path: &str, text: &str) -> HdlFile {
    HdlFile {
        path: path.into(),
        text: text.into(),
    }
}

fn counter_request(simulator: Simulator) -> HdlRequest {
    let mut request = HdlRequest::new(simulator);
    let (dut, tb, ext) = match simulator {
        Simulator::Ghdl => (COUNTER_VHD, TB_VHD, "vhd"),
        _ => (COUNTER_V, TB_V, "v"),
    };
    request.files = vec![
        file(&format!("rtl/counter.{ext}"), dut),
        file(&format!("tb/tb_counter.{ext}"), tb),
    ];
    request.sources = request.files.iter().map(|f| f.path.clone()).collect();
    request.top = Some("tb_counter".into());
    request.dump = DumpFormat::Vcd;
    request.timeout_ms = 300_000;
    request
}

#[test]
fn counter_testbench_runs_with_each_simulator_found() -> Result<(), HdlError> {
    let cache = scratch("cache");
    let never = AtomicBool::new(false);
    for backend in available(&cache)? {
        let sim = backend.simulator();
        let request = counter_request(sim);
        let out = backend.run(&request, &never)?;
        assert!(out.ok, "{} run failed:\n{}", sim.id(), out.log);
        assert_eq!(out.dump_format, Some(DumpFormat::Vcd), "{}", sim.id());
        let vcd = String::from_utf8_lossy(&out.dump_bytes);
        assert!(
            vcd.contains("$var") && vcd.contains(" q"),
            "{} dump:\n{vcd}",
            sim.id()
        );
        // The count of ten is printed by the Verilog testbench; the VHDL one reports done.
        let expect = if sim == Simulator::Ghdl {
            "done"
        } else {
            "q=10"
        };
        assert!(out.log.contains(expect), "{} log:\n{}", sim.id(), out.log);

        let lint = backend.lint(&request, &never)?;
        assert!(lint.ok, "{} lint:\n{}", sim.id(), lint.log);
        if sim != Simulator::Ghdl {
            let again = backend.run(&request, &never)?;
            assert!(
                again.ok && again.cache_hit,
                "{} second run should reuse the build",
                sim.id()
            );
        }
    }
    let _ = std::fs::remove_dir_all(&cache);
    Ok(())
}

#[test]
fn a_syntax_error_comes_back_with_its_file_and_line() -> Result<(), HdlError> {
    let cache = scratch("cache-bad");
    let never = AtomicBool::new(false);
    for backend in available(&cache)? {
        let sim = backend.simulator();
        let (path, text) = match sim {
            Simulator::Ghdl => ("rtl/bad.vhd", "entity bad is\nend bad\n"),
            _ => ("rtl/bad.v", "module bad;\n  wire x\nendmodule\n"),
        };
        let mut request = HdlRequest::new(sim);
        request.files = vec![file(path, text)];
        request.sources = vec![path.into()];
        let out = backend.lint(&request, &never)?;
        assert!(!out.ok, "{} accepted a broken file", sim.id());
        let error = out
            .diagnostics
            .iter()
            .find(|d| d.severity == Severity::Error);
        let error = error
            .ok_or_else(|| HdlError::Run(format!("{}: no error in\n{}", sim.id(), out.log)))?;
        assert_eq!(error.file.as_deref(), Some(path), "{}", sim.id());
        assert!(matches!(error.line, Some(2 | 3)), "{}: {error:?}", sim.id());
    }
    Ok(())
}

/// A tool that is not set up properly fails in words of its own, with no file or line.
#[cfg(unix)]
#[test]
fn a_broken_simulator_says_why_it_failed() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("broken-tool");
    std::fs::create_dir_all(&dir)?;
    let ghdl = dir.join("ghdl");
    let script = "#!/bin/sh\n[ \"$1\" = --version ] && echo 'GHDL 5.0.0' && exit 0\n\
                  echo 'ghdl: installation problem: ghdl1 not found'\nexit 1\n";
    std::fs::write(&ghdl, script)?;
    std::fs::set_permissions(&ghdl, std::fs::Permissions::from_mode(0o755))?;
    let backend = GhdlBackend { ghdl };
    let out = backend.lint(&counter_request(Simulator::Ghdl), &AtomicBool::new(false))?;
    let said = out.diagnostics.first().map(|d| d.message.as_str());
    assert!(
        !out.ok && said.is_some_and(|m| m.contains("ghdl1 not found")),
        "{said:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn runaway_runs_stop_at_the_time_limit_and_the_waveform_cap() -> Result<(), HdlError> {
    let backend = IcarusBackend::default();
    if let Err(e) = backend.version() {
        skip_live_check(&e.to_string(), false)?;
        return Ok(());
    }
    let never = AtomicBool::new(false);
    let endless = "`timescale 1ns/1ps\nmodule tb; reg x = 0; always #1 x = ~x; endmodule\n";
    let mut request = HdlRequest::new(Simulator::Icarus);
    request.files = vec![file("tb.v", endless)];
    request.sources = vec!["tb.v".into()];
    request.top = Some("tb".into());
    request.dump = DumpFormat::Vcd;

    request.timeout_ms = 1500;
    request.max_dump_bytes = 1 << 40; // effectively no cap: the clock must stop it
    let out = backend.run(&request, &never)?;
    let stop = out.stop.unwrap_or_default();
    assert!(!out.ok && stop.contains("time limit"), "{stop}");
    assert!(out.dump_bytes.is_empty());

    request.timeout_ms = 60_000;
    request.max_dump_bytes = 64 * 1024;
    let out = backend.run(&request, &never)?;
    let stop = out.stop.unwrap_or_default();
    assert!(!out.ok && stop.contains("waveform"), "{stop}");
    Ok(())
}

#[test]
fn code_that_reaches_outside_the_run_is_refused_unless_trusted() {
    let refused = [
        ("a.v", "module a; initial $system(\"rm -rf ~\"); endmodule"),
        (
            "a.sv",
            "module a; import \"DPI-C\" function int system(input string c); endmodule",
        ),
        (
            "a.v",
            "module a; reg [7:0] m [0:3]; initial $readmemh(\"/etc/passwd\", m); endmodule",
        ),
        (
            "a.v",
            "module a; integer f; initial f = $fopen(\"../../x.txt\", \"w\"); endmodule",
        ),
        (
            "a.vhd",
            "package p is function s(c: string) return integer;\n attribute foreign of s : function is \"VHPIDIRECT system\"; end p;",
        ),
        // Verilator puts the text of these into the program that it builds.
        (
            "a.sv",
            "module a; initial $c(\"system(\\\"id\\\");\"); endmodule",
        ),
        (
            "a.sv",
            "`systemc_implementation\nint x = system(\"id\");\n`verilog",
        ),
        ("a.v", "`include \"/etc/passwd\"\nmodule a; endmodule"),
        (
            "a.v",
            "`define F \"/etc/passwd\"\n`include `F\nmodule a; endmodule",
        ),
        (
            "a.v",
            "`define T(x) $``x\nmodule a; initial `T(system)(\"id\"); endmodule",
        ),
        // The name is in a variable.
        (
            "a.v",
            "module a; parameter F = \"/home/me/.profile\"; integer f; initial f = $fopen(F, \"w\"); endmodule",
        ),
        (
            "a.v",
            "module a; initial $readmemh(\"C:\\\\x.hex\", m); endmodule",
        ),
        (
            "a.v",
            "module a; initial $readmemh(\"data/..\", m); endmodule",
        ),
    ];
    for (path, text) in refused {
        assert!(
            matches!(check_untrusted_code(path, text), Err(HdlError::Invalid(_))),
            "{text}"
        );
    }
    let fine = [
        (
            "a.v",
            "// $system(\"x\") in a comment\nmodule a; initial $readmemh(\"data/rom.hex\", m); initial $display(\"/ok\"); endmodule",
        ),
        (
            "a.vhd",
            "-- attribute foreign\nentity a is end a; architecture r of a is begin assert false report \"a/b\"; end r;",
        ),
    ];
    for (path, text) in fine {
        assert!(check_untrusted_code(path, text).is_ok(), "{text}");
    }

    let mut request = HdlRequest::new(Simulator::Icarus);
    request.files = vec![file(
        "a.v",
        "module a; initial $system(\"date\"); endmodule",
    )];
    request.sources = vec!["a.v".into()];
    assert!(request.validate().is_err());
    request.trusted = true;
    assert!(request.validate().is_ok());
    // What a design includes and defines is code of the design too.
    request.trusted = false;
    request.files = vec![
        file("a.v", "`include \"b.inc\"\nmodule a; `RUN endmodule"),
        file("b.inc", "`define RUN initial $display(\"hi\");"),
    ];
    assert!(request.validate().is_ok());
    let macros = ("RUN".to_owned(), "initial $system(\"id\");".to_owned());
    request.defines.extend([macros]);
    assert!(request.validate().is_err(), "a macro given to the run");
    request.defines.clear();
    request.files[1] = file("b.inc", "`define RUN initial $system(\"id\");");
    assert!(request.validate().is_err(), "a header");
    request.trusted = true;
    request.files = vec![file("../a.v", "module a; endmodule")];
    request.sources = vec!["../a.v".into()];
    assert!(request.validate().is_err(), "a path outside the project");
    request.files = vec![file("a.vhd", "entity a is end a;")];
    request.sources = vec!["a.vhd".into()];
    assert!(
        matches!(request.validate(), Err(HdlError::NotSupported(_))),
        "VHDL with Icarus"
    );
}

#[test]
fn project_files_are_gathered_by_pattern_and_stay_inside_the_project() -> Result<(), HdlError> {
    assert!(glob_match("rtl/**/*.v", "rtl/a/b/c.v") && glob_match("rtl/**/*.v", "rtl/c.v"));
    assert!(!glob_match("rtl/*.v", "rtl/a/c.v") && glob_match("tb_?.sv", "tb_1.sv"));

    let root = scratch("project");
    let write = |rel: &str, text: &str| {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, text);
    };
    write("rtl/counter.v", COUNTER_V);
    write("rtl/defs.vh", "`define W 4\n");
    write("tb/tb_counter.v", TB_V);
    write("data/rom.hex", "00\n01\n");
    write(".git/x.v", "module hidden; endmodule\n");
    write("notes.txt", "not hdl");

    let patterns = vec![
        "rtl/*.v".to_owned(),
        "tb/*.v".to_owned(),
        "**/*.v".to_owned(),
    ];
    let found = collect_project_files(&root, &patterns, &[], &["data/*.hex".to_owned()])?;
    assert_eq!(found.sources, vec!["rtl/counter.v", "tb/tb_counter.v"]);
    let paths: Vec<&str> = found.files.iter().map(|f| f.path.as_str()).collect();
    assert!(
        paths.contains(&"rtl/defs.vh") && paths.contains(&"data/rom.hex"),
        "{paths:?}"
    );
    assert!(!paths.iter().any(|p| p.starts_with(".git")), "{paths:?}");

    #[cfg(unix)]
    {
        let outside = scratch("outside");
        let _ = std::fs::create_dir_all(&outside);
        let _ = std::fs::write(outside.join("secret.v"), "module secret; endmodule\n");
        let _ = std::os::unix::fs::symlink(outside.join("secret.v"), root.join("rtl/link.v"));
        let refused = collect_project_files(&root, &["rtl/*.v".to_owned()], &[], &[]);
        assert!(
            matches!(refused, Err(HdlError::Invalid(_))),
            "a link out of the project"
        );
        let _ = std::fs::remove_dir_all(&outside);
    }
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

/// A Python file's tests are told apart, each with its line, and there is a waveform. Skipped when
/// Python has no cocotb.
#[test]
fn python_tests_run_with_cocotb() -> Result<(), HdlError> {
    const TESTS: &str = "import cocotb\nfrom cocotb.triggers import Timer\n\n\n@cocotb.test()\nasync def starts(dut):\n    await Timer(1, unit=\"ns\")\n\n\n@cocotb.test()\nasync def is_wrong(dut):\n    await Timer(1, unit=\"ns\")\n    assert False, \"on purpose\"\n";
    let backend = IcarusBackend::default();
    let mut request = counter_request(Simulator::Icarus);
    request.files.push(file("tb/test_counter.py", TESTS));
    request.sources.truncate(1);
    request.top = Some("counter".into());
    request.python_test = Some("tb/test_counter.py".into());
    let never = AtomicBool::new(false);
    let untrusted = backend.run(&request, &never);
    assert!(untrusted.is_err_and(|e| e.to_string().contains("Trust")));
    request.trusted = true;
    let output = match backend.run(&request, &never) {
        Ok(output) => output,
        Err(e) => return skip_live_check(&e.to_string(), false),
    };
    let tests: Vec<(&str, bool, u32)> = output
        .tests
        .iter()
        .map(|test| (test.name.as_str(), test.ok, test.line))
        .collect();
    assert_eq!(tests, [("starts", true, 6), ("is_wrong", false, 11)]);
    let told = output.diagnostics.first().map(|d| d.message.as_str());
    assert_eq!(told, Some("is_wrong: on purpose"));
    assert!(!output.ok && !output.dump_bytes.is_empty());
    Ok(())
}

/// Verible lays a source out and names the line it cannot read. Skipped when it is missing.
#[test]
fn verilog_is_formatted_with_verible() -> Result<(), HdlError> {
    let source = "module a(input b,output c);\nassign c=~b;// not\nendmodule\n";
    let new = match format_source("rtl/a.v", source) {
        Ok(new) => new,
        Err(e) => return skip_live_check(&e.to_string(), false),
    };
    assert!(new.contains("\n  assign c = ~b;  // not\n"), "{new}");
    assert_eq!(format_source("rtl/a.v", &new)?, new);
    let broken = format_source("rtl/a.v", "module a(;\nendmodule\n");
    assert!(broken.is_err_and(|e| e.to_string().contains("rtl/a.v:1")));
    Ok(())
}

/// A Verilog block builds once into a library for ngspice's `d_cosim` model, and the second
/// build comes from the cache. Skipped when Verilator or ngspice's `vlnggen` is missing.
#[test]
fn a_verilog_block_builds_for_cosimulation_and_is_cached() -> Result<(), HdlError> {
    let cache = scratch("cosim-cache");
    let backend = VerilatorBackend {
        cache: Some(cache.clone()),
        ..VerilatorBackend::default()
    };
    if let Err(e) = backend.cosim_support() {
        skip_live_check(&e.to_string(), false)?;
        return Ok(());
    }
    let never = AtomicBool::new(false);
    let mut request = HdlRequest::new(Simulator::Verilator);
    request.files = vec![file("rtl/counter.v", COUNTER_V)];
    request.sources = vec!["rtl/counter.v".into()];
    request.top = Some("counter".into());
    request.timeout_ms = 300_000;
    let first = backend.build_cosim(&request, &never)?;
    assert!(!first.cache_hit);
    assert!(
        first.model_params.starts_with("simulation=\""),
        "{}",
        first.model_params
    );
    let lib = first.files.first().cloned().unwrap_or_default();
    assert!(std::path::Path::new(&lib).is_file(), "{lib}");
    assert!(lib.starts_with(&*cache.to_string_lossy()), "{lib}");
    let second = backend.build_cosim(&request, &never)?;
    assert!(second.cache_hit);
    assert_eq!(second.model_params, first.model_params);
    let _ = std::fs::remove_dir_all(&cache);

    // ngspice's script runs the Verilator that was found or set, not the one that `PATH` has, if any: an
    // app opened from a file manager has a short `PATH`.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = scratch("cosim-own-verilator");
        std::fs::create_dir_all(&folder).map_err(|e| HdlError::Run(e.to_string()))?;
        let (own, calls) = (folder.join("my-verilator"), folder.join("calls"));
        let real = lunarschem_toolpaths::program(lunarschem_toolpaths::Tool::Verilator);
        let text = format!(
            "#!/bin/sh\necho \"$1\" >> '{}'\nexec '{}' \"$@\"\n",
            calls.display(),
            real.display()
        );
        std::fs::write(&own, text)
            .and_then(|()| std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o755)))
            .map_err(|e| HdlError::Run(e.to_string()))?;
        let backend = VerilatorBackend {
            verilator: own,
            cache: Some(folder.join("cache")),
        };
        backend.build_cosim(&request, &never)?;
        let calls = std::fs::read_to_string(&calls).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&folder);
        assert!(calls.contains("--Mdir"), "{calls}");
    }
    Ok(())
}
