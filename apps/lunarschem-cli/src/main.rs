// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless CLI adapter over [`lunarschem_engine::Session`].
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

// Commands are grouped into folders; each module keeps its path through these imports.
mod assets;
mod checks;
mod control;
mod design;
mod flags;
mod serve;
mod simulate;
mod workspace;

use checks::{layout_cmd, lvs_cmd, pex_cmd, verify_cmd};
use control::{connect, exec, mcp, rpc};
use design::{erc, export, lib_cmd, make_symbol, netlist, render};
use simulate::{
    hdl_cmd, sim, sim_bridge, sim_bridge_hdl, sim_bridge_layout, sim_bridge_models,
    sim_bridge_veriloga,
};

use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    lunarschem_toolpaths::register_bundled_tools();
    let mut args: Vec<String> = env::args().skip(1).collect();
    if let Err(err) = workspace::globals::take(&mut args) {
        eprintln!("error: {err}");
        return ExitCode::FAILURE;
    }
    // Asking for help is no mistake, whatever stands beside it.
    let help = |arg: &String| arg == "--help" || arg == "-h";
    if args.iter().skip(1).any(help)
        && let Some(text) = args.first().and_then(|command| usage_of(command))
    {
        println!("{text}");
        return ExitCode::SUCCESS;
    }
    match args.first().map(String::as_str) {
        None => {
            print_usage();
            ExitCode::SUCCESS
        }
        Some("--version" | "-V") => {
            println!("lunarschem-cli {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("render") => run_subcommand(render::run_render(args.get(1..).unwrap_or(&[]))),
        Some("netlist") => run_subcommand(netlist::run_netlist(args.get(1..).unwrap_or(&[]))),
        Some("erc") => run_subcommand(erc::run_erc_cli(args.get(1..).unwrap_or(&[]))),
        Some("export") => run_subcommand(export::run_export(args.get(1..).unwrap_or(&[]))),
        Some("make-symbol") => {
            run_subcommand(make_symbol::run_make_symbol(args.get(1..).unwrap_or(&[])))
        }
        Some("exec") => run_subcommand(exec::run_exec(args.get(1..).unwrap_or(&[]))),
        Some("mcp") => run_subcommand(mcp::run_mcp(args.get(1..).unwrap_or(&[]))),
        Some("rpc") => run_subcommand(rpc::run_rpc(args.get(1..).unwrap_or(&[]))),
        Some("connect") => run_subcommand(connect::run_connect(args.get(1..).unwrap_or(&[]))),
        Some("sim") => run_subcommand(sim::run_sim(args.get(1..).unwrap_or(&[]))),
        Some("sim-bridge") => {
            run_subcommand(sim_bridge::run_sim_bridge(args.get(1..).unwrap_or(&[])))
        }
        Some("serve") => run_subcommand(serve::run_serve(args.get(1..).unwrap_or(&[]))),
        Some("layout") => run_subcommand(layout_cmd::run_layout(args.get(1..).unwrap_or(&[]))),
        Some("lvs") => lvs_cmd::run_lvs(args.get(1..).unwrap_or(&[])),
        Some("pex") => pex_cmd::run_pex(args.get(1..).unwrap_or(&[])),
        Some("drc") => verify_cmd::run_drc(args.get(1..).unwrap_or(&[])),
        Some("hdl") => hdl_cmd::run_hdl(args.get(1..).unwrap_or(&[])),
        Some("lib") if args.get(1).is_some_and(|a| a == "add") => {
            run_subcommand(workspace::run_lib_add(args.get(2..).unwrap_or(&[])))
        }
        Some("lib") => run_subcommand(lib_cmd::run_lib(args.get(1..).unwrap_or(&[]))),
        Some(cmd) if workspace::COMMANDS.contains(&cmd) => {
            workspace::run(cmd, args.get(1..).unwrap_or(&[]))
        }
        Some("--help" | "-h" | "help") => {
            print_usage();
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown subcommand `{other}`");
            print_usage();
            ExitCode::FAILURE
        }
    }
}

fn run_subcommand(res: Result<(), String>) -> ExitCode {
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {}", flags::with_flag_names(&err));
            ExitCode::FAILURE
        }
    }
}

/// The whole help text. Commands stand one to a line, and the options of every command at the end.
const USAGE: &str = "usage:\n  \
         lunarschem-cli render <input> -o <output> [--lib <dir>]... [--descend <inst>]... [--format svg|png] [--palette dark_ic|light_cad|paper] [--width N] [--height N] [--padding F] [--grid]\n  \
         lunarschem-cli netlist <input> [-o <output>] [--format spice|verilog|vhdl] [--lib <dir>]... [--descend <inst>]... [--rcfile <path>] [--project <path>] [--no-rcfile] [--strict] [--top-is-subckt] [--uppercase-subckt] [--flat] [--no-spiceprefix] [--lvs-netlist] [--lvs-ignore] [--simulator <name>] [--verilog-1995] [--verilog-2001] [--bitblast] [--split-files] [--json]\n  \
         lunarschem-cli erc <input> [--lib <dir>]... [--descend <inst>]... [--rcfile <path>] [--project <path>] [--no-rcfile] [--hierarchy] [--check-grid <step>] [--strict] [--json]\n  \
         lunarschem-cli export <input> -o <output> [--format native|xschem|xschem-project] [--lib <dir>]... [--descend <inst>]... [--json]\n  \
         lunarschem-cli make-symbol <input> [-o <output>] [--lib <dir>]... [--descend <inst>]... [--layout classic|power-tb] [--width N] [--spacing N] [--format native|xschem] [--no-preserve-props] [--json]\n  \
         lunarschem-cli exec [<input> | --new] [--name <doc>] [--lib <dir>]... [--descend <inst>]... [--cmd <id> [<json>]]... [--batch <file|->] [--batch-label <label>] [-o <output>] [--format native|xschem] [--render <out>] [--palette <preset>] [--width N] [--height N] [--padding F] [--grid] [--netlist <out>] [--flat] [--json]\n  \
         lunarschem-cli mcp [--open <file>] [--lib <dir>]... [--descend <inst>]... | [--connect | --connect-session <file> | --addr <host:port> --token <tok>] [--assistant]\n  \
         lunarschem-cli rpc [--open <file> | --new] [--name <doc>] [--lib <dir>]... [--descend <inst>]... [--rcfile <path>] [--project <path>] [--no-rcfile]\n  \
         lunarschem-cli connect [--session <file> | --addr <host:port> --token <tok>] [--ping | <cmd-id> [<json>]]\n  \
         lunarschem-cli sim [<input> | --raw <file>] [--overlay-raw <file>]... [--max-points <N>] [--signals <csv>] [--corner <name[:temp[:lib_sec]]>]... [--lib <dir>]... [--descend <inst>]... [--rcfile <path>] [--project <path>] [--no-rcfile] [--spiceinit <path>] [--op | --tran <step> <stop> [start] | --ac <dec|oct|lin> <pts> <f0> <f1> | --dc <src> <start> <stop> <step>] [--timeout <secs>] [--no-currents] [--circuit schematic|layout|both [--layout <[cell=]file>]... [--cells <csv>] [--pdk <name>] [--resistance] [--port <layout=schematic>]...] [--deck-out <file>] [--raw-out <file>] [--plot <file.svg|png>] [--signal <name>]... [--measure <name>]... [--op-summary] [--json]\n  \
         lunarschem-cli sim-bridge [--port <N>] [--token <tok>] [--allow-origin <origin>]... [--sandbox-includes <dir>]... [--timeout <secs>] [--ngspice <bin>] [--openvaf <bin>] [--osdi-cache <dir>] [--trust-hdl] [--json]\n  \
         lunarschem-cli serve [<folder>] [--host <ip>] [--port <N>] [--token <key>] [--lib <dir>]... [--timeout <secs>] [--trust-hdl] [--web-dir <dir>] [--json]\n  \
         lunarschem-cli layout inspect <file.gds|.mag|.def|.lef> [--cell <name>] [--pdk <name>] [--pdk-root <dir>] [--layer-properties <file.lyp>] [--cells] [--json]\n  \
         lunarschem-cli layout render <file.gds|.mag|.def|.lef> -o <out.png|out.svg> [--cell <name>] [--pdk <name>] [--view <x0,y0,x1,y1>] [--layer <name>]... [--width N] [--height N]\n  \
         lunarschem-cli drc <file.gds|file.mag> [--tool klayout|magic] [--cell <name>] [--pdk <name>] [--pdk-root <dir>] [--timeout <secs>] [--deck <file>] [--deck-option <name=value>]... [--max-markers <N>] [--render <out.png|out.svg>] [--log <file>] [--json]\n  \
         lunarschem-cli lvs <file.gds|file.mag> <design.sch|netlist.spice> [--tool netgen|klayout] [--no-connection-check] [--deck-option <name=value>]... [--cell <layout cell>] [--schematic-cell <name>] [--include <file.spice>]... [--black-box <cell>]... [--pdk <name>] [--pdk-root <dir>] [--lib <dir>]... [--rcfile <file>] [--timeout <secs>] [--max-differences <N>] [--layout-netlist <out.spice>] [--log <file>] [--json]\n  \
         lunarschem-cli pex <file.gds|file.mag> [--cell <name>] [--resistance] [--no-connection-check] [-o <out.spice>] [--testbench <tb.sch|tb.spice> [--tran <step,stop>] [--signals <a,b,...>] [--plot <out.png|out.svg>] [--port <layout=schematic>]... [--lib <dir>]... [--rcfile <file>]] [--pdk <name>] [--pdk-root <dir>] [--timeout <secs>] [--log <file>] [--json]\n  \
         lunarschem-cli hdl sources [<pattern>]... [--project <dir>] [--source <pattern>]... [--include <dir>]... [--define <name=value>]... [--json]\n  \
         lunarschem-cli hdl lint|sim [<pattern>]... [--project <dir>] [--source <pattern>]... [--include <dir>]... [--data <pattern>]... [--define <name=value>]... [--simulator icarus|verilator|ghdl] [--top <name>] [--standard 2001|2005|2012] [--vhdl-standard 93|02|08] [--dump fst|vcd] [--dump-out <file.fst|file.vcd>] [--end <secs>] [--timeout <secs>] [--max-dump-bytes <N>] [--schematic <file.sch>] [--trusted] [--log <file>] [--json]\n  \
         lunarschem-cli hdl format <file>... [--check]\n  \
         lunarschem-cli hdl draw [<source>...] [--project <dir>] [--module <name>] [--out <file.lsch>] [--force] [--json]\n  \
         lunarschem-cli hdl test [<test>]... [--project <dir>] [--source <pattern>]... [--simulator icarus|verilator|ghdl] [--timeout <secs>] [--trusted] [--json]\n  \
         lunarschem-cli hdl layout [<pattern>]... [--project <dir>] [--source <pattern>]... [--top <name>] [--clock-port <name>] [--clock-period <ns>] [--utilization <percent>] [--pdk <name>] [--pdk-root <dir>] [--cell-library <name>] [--out <dir>] [--timeout <secs>] [--container|--no-container] [--trusted] [--json]\n  \
         lunarschem-cli hdl symbol --module <name> [<pattern>]... [--project <dir>] [--source <pattern>]... [--include <dir>]... [--out <file.lsym>] [--force] [--json]\n  \
         lunarschem-cli lib <list|search <query>|inspect <id>> [--lib <dir>]... [--library <name>] [--category <cat>] [--kind <project|pdk|user|builtin>] [--limit <N>] [--png <out.png>] [--palette <preset>] [--json]\n\n\
         workspace:\n  \
         lunarschem-cli new <dir> [--name <name>] [--pdk <name>] [--kind analog|digital|mixed] [--yaml] [--no-ci] [--no-hooks] [--no-git]\n  \
         lunarschem-cli init [<dir>] [--name <name>] [--yaml] [--force]\n  \
         lunarschem-cli check [--json]\n  \
         lunarschem-cli doctor [--json] [--fix [--yes]]\n  \
         lunarschem-cli tools [--versions] [--json]\n  \
         lunarschem-cli config <list | get <key> | set <key> <value> | unset <key>> [--local] [--json]\n  \
         lunarschem-cli pdk use <name> [--corner <corner>] [--root <dir>] [--local]\n  \
         lunarschem-cli lib add <dir> [--local]\n  \
         lunarschem-cli list [--json]\n  \
         lunarschem-cli test [<testbench>]... [--corner <name>] [--circuit schematic|layout|both] [--timeout <secs>] [--json]\n  \
         lunarschem-cli clean [--dry-run] [--hdl-cache]\n  \
         lunarschem-cli lock [--check]\n  \
         lunarschem-cli watch [check|test] [--interval <secs>]\n  \
         lunarschem-cli completions <bash|zsh|fish>\n\n\
         global flags (any subcommand):\n  \
         --workspace <dir>       use this workspace instead of the one found from the input\n  \
         --tool <name>=<path>    use this program or folder for one run (ngspice, ghdl, pdk_root, ...)\n  \
         --help                  the options of the command\n  \
         --version               the version of LunarSchem";

pub(crate) fn print_usage() {
    println!("{USAGE}");
}

/// The lines of the help text that are about `command`, and the options of every command.
fn usage_of(command: &str) -> Option<String> {
    let (commands, global) = USAGE.split_once("\nglobal flags")?;
    let start = format!("lunarschem-cli {command}");
    let own: Vec<&str> = commands
        .lines()
        .filter(|line| {
            let rest = line.trim_start().strip_prefix(&start);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\n']))
        })
        .collect();
    (!own.is_empty()).then(|| format!("usage:\n{}\n\nglobal flags{global}", own.join("\n")))
}
