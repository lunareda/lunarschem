// SPDX-License-Identifier: GPL-3.0-or-later
//! The `hdl.*` commands: sources from text or a project folder, the testbench and simulator
//! they pick, the code they refuse, and a run whose waveform loads as the results. Runs skip
//! a simulator that is not installed.

use lunarschem_engine::Session;
use lunarschem_hdl::Simulator;
use lunarschem_hdl::native::{native_backends, skip_live_check};
use serde_json::{Value, json};

const COUNTER_V: &str = include_str!("../../hdl/tests/fixtures/counter.v");
const TB_V: &str = include_str!("../../hdl/tests/fixtures/tb_counter.v");
const COUNTER_VHD: &str = include_str!("../../hdl/tests/fixtures/counter.vhd");
const TB_VHD: &str = include_str!("../../hdl/tests/fixtures/tb_counter.vhd");

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn verilog_files() -> Value {
    json!([
        { "path": "rtl/counter.v", "text": COUNTER_V },
        { "path": "tb/tb_counter.v", "text": TB_V }
    ])
}

fn found(simulator: Simulator) -> bool {
    native_backends()
        .iter()
        .find(|b| b.simulator() == simulator)
        .is_some_and(|b| b.version().is_ok())
}

/// The digital groups' scopes in a loaded result.
fn scopes(summary: &Value) -> Vec<String> {
    summary["loaded"]["plots"][0]["digital"]
        .as_array()
        .map(|groups| {
            groups
                .iter()
                .filter_map(|g| g["scope"].as_str().map(ToOwned::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The top, its clock and the sources it needs are worked out, and a testbench is left out.
#[test]
fn a_layout_run_is_prepared_from_the_sources() -> TestResult {
    let pdks = std::env::temp_dir().join(format!("lunarschem_layout_pdks_{}", std::process::id()));
    std::fs::create_dir_all(pdks.join("sky130A/libs.tech/magic"))?;
    let mut s = Session::new();
    s.set_tool_host(Some(std::sync::Arc::new(
        lunarschem_engine::native_tool_host(),
    )));
    let chip = "module chip(input sys_clk, output [7:0] q);\n  counter u (.clk(sys_clk), .q(q));\nendmodule\n";
    let files = json!([
        { "path": "rtl/counter.v", "text": COUNTER_V },
        { "path": "rtl/chip.v", "text": chip },
        { "path": "rtl/unused.v", "text": "module unused(input a); endmodule" },
        { "path": "tb/tb_counter.v", "text": TB_V }
    ]);
    let mut params = json!({ "files": files, "pdk": "sky130A", "pdk_root": pdks, "out_dir": "/o" });
    let error = s.hdl_layout_prepare(&params).err().map(|e| e.to_string());
    assert!(
        error.is_some_and(|e| e.contains("chip, unused")),
        "it asks which"
    );
    params["top"] = json!("chip");
    s.execute(
        "project.config.load_toml",
        &json!({ "text": "[digital.layout]\nclock_period_ns = 8.5\n", "source": "/p/lunarschem.toml" }),
    )?;
    let request = s.hdl_layout_prepare(&params)?;
    assert_eq!(request.design.sources, ["rtl/counter.v", "rtl/chip.v"]);
    assert_eq!(request.design.files.len(), 2);
    assert_eq!(request.clock.port.as_deref(), Some("sys_clk"));
    assert_eq!(request.clock.period_ns.to_string(), "8.5");
    let _ = std::fs::remove_dir_all(&pdks);
    Ok(())
}

/// Following and changing a name through the files, as an editor or an agent does.
#[test]
fn a_name_is_found_and_renamed_across_files() -> TestResult {
    let mut s = Session::new();
    let mut params = json!({ "files": verilog_files(), "path": "tb/tb_counter.v" });
    let instance = TB_V
        .lines()
        .position(|l| l.trim_start().starts_with("counter"));
    params["line"] = json!(instance.map_or(0, |l| l + 1));
    params["column"] = json!(
        instance
            .and_then(|l| TB_V.lines().nth(l)?.find("counter"))
            .map_or(0, |c| c + 1)
    );
    let found = s.execute("hdl.definition", &params)?;
    assert_eq!(found["path"], "rtl/counter.v", "{found}");
    params["name"] = json!("count8");
    let renamed = s.execute("hdl.rename", &params)?;
    let files = renamed["files"].as_array().ok_or("no files")?;
    assert_eq!(files.len(), 2);
    let text = files[1]["text"].as_str().unwrap_or_default();
    assert!(text.contains("count8 ") && text.contains("module tb_counter"));
    params["name"] = json!("endmodule");
    assert!(s.execute("hdl.rename", &params).is_err());
    Ok(())
}

#[test]
fn sources_are_listed_and_the_run_is_prepared_from_them() -> TestResult {
    let mut s = Session::new();
    let listed = s.execute("hdl.sources.list", &json!({ "files": verilog_files() }))?;
    assert_eq!(listed["testbenches"], json!(["tb_counter"]));
    assert_eq!(listed["sources"][0]["modules"][0]["name"], "counter");

    let inspected = s.execute(
        "hdl.inspect",
        &json!({ "files": verilog_files(), "module": "counter" }),
    )?;
    assert_eq!(inspected["path"], "rtl/counter.v");
    assert!(
        inspected["module"]["ports"]
            .as_array()
            .is_some_and(|p| p.len() == 4)
    );

    // The only testbench is the top; with no simulator attached, the run says so.
    let prepared = s.execute(
        "hdl.sim.prepare",
        &json!({ "files": verilog_files(), "end_time": 2e-7, "dump": "vcd" }),
    )?;
    assert_eq!(prepared["simulator"], "icarus");
    assert_eq!(prepared["top"], "tb_counter");
    assert_eq!(prepared["end_time_ps"], 200_000);
    assert_eq!(prepared["available"], false);
    assert!(!s.is_enabled("hdl.sim.run"));
    assert!(
        s.execute("hdl.sim.run", &json!({ "files": verilog_files() }))
            .is_err()
    );

    // VHDL sources go to GHDL, whatever lunarschem.toml names.
    s.execute(
        "project.config.load_toml",
        &json!({ "text": "[digital]\nsimulator = \"verilator\"\n" }),
    )?;
    let vhdl = json!([
        { "path": "counter.vhd", "text": COUNTER_VHD },
        { "path": "tb_counter.vhd", "text": TB_VHD }
    ]);
    let prepared = s.execute("hdl.sim.prepare", &json!({ "files": vhdl }))?;
    assert_eq!(prepared["simulator"], "ghdl");
    let prepared = s.execute("hdl.sim.prepare", &json!({ "files": verilog_files() }))?;
    assert_eq!(prepared["simulator"], "verilator");
    Ok(())
}

#[test]
fn code_that_runs_commands_is_refused_until_the_run_is_trusted() -> TestResult {
    let s = &mut Session::new();
    let tb = "module tb; initial $system(\"date\"); endmodule\n";
    let files = json!([{ "path": "tb.v", "text": tb }]);
    let refused = s.execute("hdl.sim.prepare", &json!({ "files": files }));
    let message = refused.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(message.contains("tb.v line 1"), "{message}");
    let trusted = s.execute(
        "hdl.sim.prepare",
        &json!({ "files": files, "trusted": true }),
    )?;
    assert_eq!(trusted["trusted"], true);

    // Paths that leave the project are refused before anything is read.
    let outside = json!([{ "path": "../x.v", "text": "module x; endmodule" }]);
    assert!(
        s.execute("hdl.sources.list", &json!({ "files": outside }))
            .is_err()
    );
    Ok(())
}

#[test]
fn a_testbench_run_loads_its_waveform_as_the_results() -> TestResult {
    let mut s = Session::new();
    s.set_hdl_backends(native_backends());
    let status = s.execute("hdl.sim.status", &json!({}))?;
    assert_eq!(status["simulators"].as_array().map(Vec::len), Some(3));

    if found(Simulator::Icarus) {
        let run = s.execute("hdl.sim.run", &json!({ "files": verilog_files() }))?;
        assert_eq!(run["ok"], true, "{run}");
        assert!(
            scopes(&run).iter().any(|scope| scope == "tb_counter.dut"),
            "{run}"
        );
        assert!(
            run["log_tail"]
                .as_str()
                .is_some_and(|log| log.contains("q=10"))
        );
        assert_eq!(
            s.execute("hdl.sim.status", &json!({}))?["last_run"]["ok"],
            true
        );

        // A broken file is listed with its line, and nothing new is loaded.
        let broken = json!([{ "path": "bad.v", "text": "module tb;\n  wire x\nendmodule\n" }]);
        let lint = s.execute("hdl.lint", &json!({ "files": broken }))?;
        assert_eq!(lint["ok"], false);
        assert_eq!(lint["diagnostics"][0]["file"], "bad.v");
        let missing = s.execute(
            "hdl.lint",
            &json!({ "files": verilog_files(), "top": "nope" }),
        )?;
        assert!(
            missing["ok"] == false && missing["errors"].as_u64() >= Some(1),
            "{missing}"
        );
    } else {
        skip_live_check("Icarus Verilog is not installed", false)?;
    }
    if found(Simulator::Ghdl) {
        let vhdl = json!([
            { "path": "counter.vhd", "text": COUNTER_VHD },
            { "path": "tb_counter.vhd", "text": TB_VHD }
        ]);
        let run = s.execute("hdl.sim.run", &json!({ "files": vhdl, "append": true }))?;
        assert_eq!(run["ok"], true, "{run}");
        assert_eq!(run["loaded"]["plots"].as_array().map(Vec::len), Some(2));
    } else {
        skip_live_check("GHDL is not installed", false)?;
    }
    Ok(())
}

#[test]
fn a_project_folder_is_read_through_its_digital_settings() -> TestResult {
    if !found(Simulator::Icarus) {
        skip_live_check("Icarus Verilog is not installed", false)?;
        return Ok(());
    }
    let root = std::env::temp_dir().join(format!("lunarschem-hdl-project-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("rtl"))?;
    std::fs::create_dir_all(root.join("tb"))?;
    std::fs::write(root.join("rtl/counter.v"), COUNTER_V)?;
    std::fs::write(root.join("tb/tb_counter.v"), TB_V)?;

    let config = "[digital]\nsources = [\"rtl/*.v\", \"tb/*.v\"]\ndefault_testbench = \"tb_counter\"\ndump = \"fst\"\n";
    let mut s = Session::new();
    s.set_hdl_backends(native_backends());
    s.execute("project.config.load_toml", &json!({ "text": config }))?;
    let dir = root.to_string_lossy().into_owned();
    let run = s.execute("hdl.sim.run", &json!({ "project_dir": dir }));

    // With the workspace open, as in the app, an agent need not name the folder.
    let mut open = Session::new();
    let files = json!({ (root.join("lunarschem.toml").to_string_lossy()): config });
    open.execute("workspace.load", &json!({ "root": dir, "files": files }))?;
    let listed = open.execute("hdl.sources.list", &Value::Null);
    let _ = std::fs::remove_dir_all(&root);
    let listed = listed?;
    assert_eq!(
        listed["sources"].as_array().map(Vec::len),
        Some(2),
        "{listed}"
    );
    let run = run?;
    assert_eq!(run["ok"], true, "{run}");
    assert_eq!(run["top"], "tb_counter");
    assert!(!scopes(&run).is_empty(), "{run}");
    Ok(())
}

#[test]
fn missing_default_testbench_falls_back_or_explains_config() -> TestResult {
    let mut s = Session::new();
    s.execute(
        "project.config.load_toml",
        &json!({ "text": "[digital]\ndefault_testbench = \"tb_deleted\"\n" }),
    )?;
    // With a single real testbench present, falls back to it instead of failing on tb_deleted.
    let prepared = s.execute(
        "hdl.sim.prepare",
        &json!({
            "files": [
                { "path": "rtl/pwm.v", "text": "module pwm(input clk); endmodule\n" },
                { "path": "tb/tb_pwm.v", "text": "module tb_pwm; initial $finish; endmodule\n" }
            ]
        }),
    )?;
    assert_eq!(prepared["top"], "tb_pwm");

    // With no testbench present, reports clearly that default_testbench was not found.
    let err = s
        .execute(
            "hdl.sim.prepare",
            &json!({
                "files": [
                    { "path": "rtl/pwm.v", "text": "module pwm(input clk); endmodule\n" }
                ]
            }),
        )
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(
        err.contains("default_testbench `tb_deleted`"),
        "expected error to mention missing default_testbench, got: {err}"
    );
    Ok(())
}

/// A signal is found in the layout made from it, by the names in the DEF file beside the layout, and a
/// place of the layout leads back to the source.
#[test]
fn a_signal_is_found_in_its_layout_and_back() -> TestResult {
    let dir = std::env::temp_dir().join(format!("lunarschem_links_{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let def = "VERSION 5.8 ;\nDESIGN top ;\nUNITS DISTANCE MICRONS 1000 ;\n\
        SPECIALNETS 1 ;\n - a.state\\[1\\] + ROUTED met1 200 ( 0 0 ) ( 5000 * ) ;\nEND SPECIALNETS\nEND DESIGN\n";
    std::fs::write(dir.join("top.def"), def)?;
    let layout = dir.join("top.gds");
    let mut session = Session::new();
    let host = lunarlayout_verify::NativeToolHost::default();
    session.set_tool_host(Some(std::sync::Arc::new(host)));

    let files = json!([
        { "path": "top.v", "text": "module top(input clk);\n  sub a(.clk(clk));\nendmodule\n" },
        { "path": "sub.v", "text": "module sub(input clk);\n  reg [1:0] state;\nendmodule\n" },
    ]);
    // The one that the other is in is what the layout is of.
    let listed = session.execute("hdl.sources.list", &json!({ "files": files }))?;
    assert_eq!(listed["top"], "top");
    let place = json!({ "files": files, "path": "sub.v", "line": 2, "column": 14 });
    let paths = session.execute("hdl.path.list", &place)?;
    assert_eq!(paths["names"], json!(["a.state"]));
    let find = json!({ "layout": layout, "names": paths["names"] });
    let found = session.execute("hdl.layout.find", &find)?;
    let outline = &found["outlines_um"][0];
    assert!(
        outline
            .as_array()
            .is_some_and(|o| o.contains(&json!([5.0, 0.1]))),
        "{found}"
    );

    let at = session.execute(
        "hdl.layout.at",
        &json!({ "layout": layout, "at": [2.0, 0.0] }),
    )?;
    assert_eq!(at["net"], "a.state[1]");
    let back = json!({ "files": files, "path": at["net"], "top": at["top"] });
    let source = session.execute("hdl.path.find", &back)?;
    assert_eq!(
        (&source["path"], &source["line"]),
        (&json!("sub.v"), &json!(2))
    );
    std::fs::remove_dir_all(&dir)?;
    let gone = session.execute("hdl.layout.find", &find);
    assert!(gone.is_err_and(|e| e.to_string().contains(".def")));
    Ok(())
}
