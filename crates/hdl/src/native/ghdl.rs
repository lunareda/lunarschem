// SPDX-License-Identifier: GPL-3.0-or-later
//! GHDL: imports the VHDL files into a work library, makes the top entity and runs it.
//!
//! GHDL's work library records the absolute paths of the files it analysed, and its `mcode`
//! back end compiles in memory at run time, so there is nothing stable to cache: every run
//! analyses again, which is quick.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::{Job, Limits, RunDir, cosim, probe_version, program, run_step};
use crate::{
    CosimLibrary, DUMP_STEM, DumpFormat, HdlBackend, HdlError, HdlOutput, HdlRequest, Simulator,
};

/// The work library's folder inside the run folder.
const WORK_DIR: &str = "ferroschem_work";

/// GHDL, found as `ghdl`.
#[derive(Debug, Clone)]
pub struct GhdlBackend {
    pub ghdl: PathBuf,
}

impl Default for GhdlBackend {
    fn default() -> Self {
        Self {
            ghdl: program(ferroschem_toolpaths::Tool::Ghdl),
        }
    }
}

/// `--std=` and `--workdir=`, which every GHDL command needs in the same form.
fn common_args(request: &HdlRequest) -> Vec<OsString> {
    let standard = request.vhdl_standard.as_deref().unwrap_or("08");
    vec![
        format!("--std={standard}").into(),
        format!("--workdir={WORK_DIR}").into(),
    ]
}

fn command(verb: &str, request: &HdlRequest) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![verb.into()];
    args.extend(common_args(request));
    args
}

impl HdlBackend for GhdlBackend {
    fn simulator(&self) -> Simulator {
        Simulator::Ghdl
    }

    fn version(&self) -> Result<String, HdlError> {
        probe_version("GHDL", &self.ghdl, &["--version"], |line| {
            let rest = line.trim().strip_prefix("GHDL ")?;
            rest.split_whitespace().next().map(str::to_owned)
        })
    }

    /// With a top entity, import every file and make the top, which analyses in dependency
    /// order. Without one, analyse the files in the order given.
    fn lint(&self, request: &HdlRequest, cancel: &AtomicBool) -> Result<HdlOutput, HdlError> {
        let version = self.version().ok();
        let mut job = Job::start(request, cancel, false)?;
        job.run.write(&format!("{WORK_DIR}/.keep"), b"")?;
        if let Some(top) = &request.top {
            let mut import = command("-i", request);
            import.extend(request.sources.iter().map(OsString::from));
            if job.step("GHDL", &self.ghdl, import)? {
                let mut make = command("-m", request);
                make.push(top.into());
                job.step("GHDL", &self.ghdl, make)?;
            }
        } else {
            let mut analyse = command("-a", request);
            analyse.extend(request.sources.iter().map(OsString::from));
            job.step("GHDL", &self.ghdl, analyse)?;
        }
        job.finish(version, None)
    }

    fn run(&self, request: &HdlRequest, cancel: &AtomicBool) -> Result<HdlOutput, HdlError> {
        let top = request
            .top
            .clone()
            .ok_or_else(|| HdlError::Invalid("a run needs a top entity".into()))?;
        let version = self.version()?;
        let mut job = Job::start(request, cancel, true)?;
        job.run.write(&format!("{WORK_DIR}/.keep"), b"")?;
        let dump_file = format!("{DUMP_STEM}.{}", request.dump.id());

        let mut import = command("-i", request);
        import.extend(request.sources.iter().map(OsString::from));
        if !job.step("GHDL", &self.ghdl, import)? {
            return job.finish(Some(version), None);
        }
        let mut make = command("-m", request);
        make.push(top.clone().into());
        if !job.step("GHDL", &self.ghdl, make)? {
            return job.finish(Some(version), None);
        }
        let mut run = command("-r", request);
        run.push(top.into());
        let flag = match request.dump {
            DumpFormat::Fst => "--fst",
            DumpFormat::Vcd => "--vcd",
        };
        run.push(format!("{flag}={dump_file}").into());
        if let Some(ps) = request.end_time_ps {
            run.push(format!("--stop-time={ps}ps").into());
        }
        job.step("GHDL", &self.ghdl, run)?;
        job.finish(Some(version), Some(&dump_file))
    }

    /// VHDL blocks are built by ngspice's `ghnggen` script (ngspice 44 or later) with a GHDL
    /// that has the LLVM back end. The `mcode` back end cannot build libraries, and the GCC
    /// back end's packaged standard libraries are not built for one, so a `ghdl-llvm` beside
    /// the GHDL in use is taken when that GHDL has another back end. The script also
    /// compiles a small interface file with `clang`.
    fn cosim_support(&self) -> Result<String, HdlError> {
        let version = self.version()?;
        let script = ghnggen()?;
        let (program, generator) = self.cosim_ghdl()?;
        if cosim::on_path("clang").is_none() {
            return Err(HdlError::NotSupported(
                "VHDL blocks need clang, which ngspice's ghnggen script uses to build its GHDL interface"
                    .into(),
            ));
        }
        let reversed = ghdl_bit_order(&program, &generator, &version, &script)?;
        let order = if reversed.iter().any(|r| *r) {
            ", buses low bit first"
        } else {
            ""
        };
        Ok(format!(
            "GHDL {version} ({generator}, {}{order}) with {}",
            program.to_string_lossy(),
            script.to_string_lossy()
        ))
    }

    /// `ngspice -b ghnggen -top <entity> <sources>`.
    fn build_cosim(
        &self,
        request: &HdlRequest,
        cancel: &AtomicBool,
    ) -> Result<CosimLibrary, HdlError> {
        let module = cosim::module_of(request)?;
        let script = ghnggen()?;
        let (program, generator) = self.cosim_ghdl()?;
        let version = self.version()?;
        let reversed = ghdl_bit_order(&program, &generator, &version, &script)?;
        let versions = format!(
            "{version} {generator} / ngspice {}",
            cosim::ngspice_major()?
        );
        let mut args: Vec<OsString> = vec!["-top".into(), module.into()];
        args.extend(request.sources.iter().map(OsString::from));
        let alias = cosim::ToolAlias {
            name: "ghdl",
            program: &program,
        };
        let mut library = cosim::script_build(
            request,
            cancel,
            cosim::ScriptBuild {
                tool: "GHDL (ghnggen)",
                script: &script,
                args,
                versions: &versions,
                cache: None,
                alias: Some(alias),
                helpers: &["ghdlng.vpi"],
                port_headers: false,
            },
        )?;
        library.reversed_bits = reversed;
        Ok(library)
    }
}

/// Whether a GHDL version can host a block in ngspice. ngspice's VHDL interface finds the ports
/// by asking for the entity's ports and reads and writes them as bit vectors; GHDL 4 answers
/// neither, so its blocks build and run but never change their outputs.
fn runs_inside_ngspice(version: &str) -> bool {
    version
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|major| major.parse::<u32>().ok())
        .is_some_and(|major| major >= 5)
}

/// ngspice's script for VHDL blocks.
fn ghnggen() -> Result<PathBuf, HdlError> {
    cosim::find_script("ghnggen").ok_or_else(|| {
        HdlError::NotSupported(
            "VHDL blocks need ngspice's ghnggen script (ngspice 44 or later)".into(),
        )
    })
}

/// The code generator line of `ghdl --version`, such as `llvm 18.1.8 code generator`.
fn code_generator(program: &Path) -> Result<String, HdlError> {
    probe_version("GHDL", program, &["--version"], |line| {
        let line = line.trim();
        line.contains("code generator").then(|| {
            line.rsplit(", ")
                .next()
                .unwrap_or(line)
                .trim_end_matches(" code generator")
                .trim_end_matches(" JIT")
                .to_owned()
        })
    })
}

/// Whether `program` can analyse a one-line entity. A packaged `ghdl-llvm` sometimes lacks the
/// LLVM library it was built against, and only an actual analysis shows it. Asked once per
/// program.
fn analyses(program: &Path) -> bool {
    static SEEN: OnceLock<Mutex<BTreeMap<PathBuf, bool>>> = OnceLock::new();
    let seen = SEEN.get_or_init(|| Mutex::new(BTreeMap::new()));
    if let Some(known) = seen.lock().ok().and_then(|m| m.get(program).copied()) {
        return known;
    }
    let works = try_analyse(program).unwrap_or(false);
    if let Ok(mut m) = seen.lock() {
        m.insert(program.to_path_buf(), works);
    }
    works
}

fn try_analyse(program: &Path) -> Result<bool, HdlError> {
    let dir = RunDir::create()?;
    std::fs::write(
        dir.path().join("ferro_probe.vhd"),
        "entity ferro_probe is end entity;\narchitecture a of ferro_probe is begin end architecture;\n",
    )
    .map_err(|e| HdlError::Run(format!("cannot write a probe file: {e}")))?;
    let cancel = AtomicBool::new(false);
    let limits = Limits {
        deadline: Instant::now() + Duration::from_secs(20),
        timeout_ms: 20_000,
        cancel: &cancel,
        dump_cap: None,
        env: Vec::new(),
    };
    let mut log = String::new();
    let step = run_step(
        "GHDL",
        program,
        &["-a".into(), "ferro_probe.vhd".into()],
        dir.path(),
        &limits,
        &mut log,
        16 * 1024,
    )?;
    Ok(step.code == Some(0) && !log.contains("error"))
}

/// The check block: a two-bit input whose bits come back on two single-bit outputs, and a
/// two-bit output whose low bit follows a single-bit input. Single-bit ports have no order to
/// get wrong, so each bus is read against them.
const BIT_PROBE_VHD: &str = "library ieee;\nuse ieee.std_logic_1164.all;\n\
entity ferro_bits is\n  port (i : in std_logic; a : in std_logic_vector(1 downto 0);\n\
        o : out std_logic_vector(1 downto 0); a0 : out std_logic; a1 : out std_logic);\n\
end entity;\n\
architecture a of ferro_bits is\nbegin\n  o <= '0' & i;\n  a0 <= a(0);\n  a1 <= a(1);\nend architecture;\n";

/// An analog run around the check block. Buses are written high bit first, as the netlister
/// writes every block: the input bus gets `a_1` low and `a_0` high, and the output bus's low
/// bit `o_0` should follow `i`.
fn bit_probe_deck(model_params: &str) -> String {
    format!(
        "* FerroSchem check of how GHDL passes a bus to ngspice\n\
vin in 0 PULSE(0 1 2n 0.1n 0.1n 1 2)\n\
vlow low 0 0\n\
aadc [in in low] [i_d a_0 a_1] ferro_adc\n\
.model ferro_adc adc_bridge(in_low=0.4 in_high=0.6)\n\
ablock [i_d a_1 a_0] [o_1 o_0 b0 b1] ferro_block\n\
.model ferro_block d_cosim {model_params}\n\
adac [o_1 o_0 b0 b1] [out_msb out_lsb in_lsb in_msb] ferro_dac\n\
.model ferro_dac dac_bridge(out_low=0 out_high=1 t_rise=0.1n t_fall=0.1n)\n\
.tran 0.1n 20n\n\
.meas tran ferro_out_msb find v(out_msb) at=18n\n\
.meas tran ferro_out_lsb find v(out_lsb) at=18n\n\
.meas tran ferro_in_msb find v(in_msb) at=18n\n\
.meas tran ferro_in_lsb find v(in_lsb) at=18n\n\
.end\n"
    )
}

/// How one direction's bus came through the check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BitOrder {
    /// High bit first, as written.
    Written,
    /// Low bit first: the bus arrives reversed.
    Reversed,
    /// Neither bit came through.
    Stuck,
    /// Both bits came through set.
    Garbled,
}

/// What the check showed for buses going into and out of a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BitOrders {
    inputs: BitOrder,
    outputs: BitOrder,
}

/// A measured value from ngspice's log, such as `ferro_out_lsb = 1.000000e+00`.
fn measured(log: &str, name: &str) -> Option<f64> {
    log.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(name)?;
        let value = rest.trim_start().strip_prefix('=')?;
        value.split_whitespace().next()?.parse().ok()
    })
}

fn order_of(msb: bool, lsb: bool) -> BitOrder {
    match (msb, lsb) {
        (false, true) => BitOrder::Written,
        (true, false) => BitOrder::Reversed,
        (false, false) => BitOrder::Stuck,
        (true, true) => BitOrder::Garbled,
    }
}

/// Reads the check run's log; `None` when ngspice printed no measurement.
fn bit_orders(log: &str) -> Option<BitOrders> {
    let high = |name: &str| measured(log, name).map(|v| v > 0.5);
    Some(BitOrders {
        inputs: order_of(high("ferro_in_msb")?, high("ferro_in_lsb")?),
        outputs: order_of(high("ferro_out_msb")?, high("ferro_out_lsb")?),
    })
}

/// Which directions to reverse for this GHDL, or why it cannot host a block.
fn reversed_bits(orders: BitOrders, version: &str) -> Result<[bool; 3], String> {
    let flip = |order: BitOrder, way: &str| match order {
        BitOrder::Written => Ok(false),
        BitOrder::Reversed => Ok(true),
        BitOrder::Stuck => Err(format!("never passes a block's {way} bits through ngspice")),
        BitOrder::Garbled => Err(format!(
            "does not keep a block's {way} bits apart in ngspice"
        )),
    };
    let checked = flip(orders.inputs, "input")
        .and_then(|inputs| flip(orders.outputs, "output").map(|outputs| (inputs, outputs)));
    checked
        .map(|(inputs, outputs)| [inputs, outputs, outputs])
        .map_err(|what| {
            format!(
                "VHDL blocks inside an analog run cannot use this GHDL ({version}): a small check block showed that it {what}, so a block's results would be wrong. VHDL testbench runs still work with this GHDL"
            )
        })
}

/// The directions to reverse for one GHDL, or why it cannot host a block.
type BitAnswer = Result<[bool; 3], String>;

/// The order `program` takes a block's buses in, for each direction (inputs, outputs, inouts).
/// GHDL builds differ, and the version cannot tell: GHDL 5.1.1 and a 7.0 development build take
/// buses low bit first, and others may not. So a check block is built and run once per program,
/// and the answer is kept for later builds. Inouts follow outputs.
fn ghdl_bit_order(
    program: &Path,
    generator: &str,
    version: &str,
    script: &Path,
) -> Result<[bool; 3], HdlError> {
    static SEEN: OnceLock<Mutex<BTreeMap<PathBuf, BitAnswer>>> = OnceLock::new();
    let seen = SEEN.get_or_init(|| Mutex::new(BTreeMap::new()));
    let known = seen.lock().ok().and_then(|m| m.get(program).cloned());
    let answer = match known {
        Some(answer) => answer,
        None => {
            let orders = run_bit_probe(program, generator, version, script)?;
            let answer = reversed_bits(orders, version);
            if let Ok(mut m) = seen.lock() {
                m.insert(program.to_path_buf(), answer.clone());
            }
            answer
        }
    };
    answer.map_err(HdlError::NotSupported)
}

/// Builds the check block with `program` and runs it in ngspice.
fn run_bit_probe(
    program: &Path,
    generator: &str,
    version: &str,
    script: &Path,
) -> Result<BitOrders, HdlError> {
    let mut request = HdlRequest::new(Simulator::Ghdl);
    request.files = vec![crate::HdlFile {
        path: "ferro_bits.vhd".into(),
        text: BIT_PROBE_VHD.into(),
    }];
    request.sources = vec!["ferro_bits.vhd".into()];
    request.top = Some("ferro_bits".into());
    let cancel = AtomicBool::new(false);
    let versions = format!(
        "{version} {generator} / ngspice {} / bit check 2",
        cosim::ngspice_major()?
    );
    let library = cosim::script_build(
        &request,
        &cancel,
        cosim::ScriptBuild {
            tool: "GHDL (ghnggen)",
            script,
            args: vec!["-top".into(), "ferro_bits".into(), "ferro_bits.vhd".into()],
            versions: &versions,
            cache: None,
            alias: Some(cosim::ToolAlias {
                name: "ghdl",
                program,
            }),
            helpers: &["ghdlng.vpi"],
            port_headers: false,
        },
    )?;
    let dir = RunDir::create()?;
    std::fs::write(
        dir.path().join("ferro_bits.cir"),
        bit_probe_deck(&library.model_params),
    )
    .map_err(|e| HdlError::Run(format!("cannot write the GHDL bit check: {e}")))?;
    let limits = Limits {
        deadline: Instant::now() + Duration::from_secs(60),
        timeout_ms: 60_000,
        cancel: &cancel,
        dump_cap: None,
        env: Vec::new(),
    };
    let mut log = String::new();
    run_step(
        "ngspice",
        &cosim::ngspice(),
        &["-b".into(), "ferro_bits.cir".into()],
        dir.path(),
        &limits,
        &mut log,
        64 * 1024,
    )?;
    bit_orders(&log.to_ascii_lowercase()).ok_or_else(|| {
        let lines: Vec<&str> = log.lines().collect();
        let tail = lines.get(lines.len().saturating_sub(20)..).unwrap_or(&[]);
        HdlError::Run(format!(
            "the GHDL bit check block ran but ngspice printed no result:\n{}",
            tail.join("\n")
        ))
    })
}

impl GhdlBackend {
    /// The GHDL that can build a shared library for a block inside an analog run, and its code
    /// generator: one with the LLVM back end, at version 5.0 or newer.
    fn cosim_ghdl(&self) -> Result<(PathBuf, String), HdlError> {
        let (found, generator) = self.llvm_ghdl()?;
        // A GHDL started through a link can look for its own headers beside the link rather
        // than beside the program, so blocks are built with the program's real path, written
        // without Windows' `\\?\` prefix so that the scripts and the compiler can read it.
        let program = std::fs::canonicalize(&found).map_or(found, |real| {
            ferroschem_files::without_verbatim_prefix(&real)
        });
        let version = probe_version("GHDL", &program, &["--version"], |line| {
            let rest = line.trim().strip_prefix("GHDL ")?;
            rest.split_whitespace().next().map(str::to_owned)
        })?;
        if !runs_inside_ngspice(&version) {
            return Err(HdlError::NotSupported(format!(
                "VHDL blocks inside an analog run need GHDL 5.0 or newer; GHDL {version} does not list an entity's ports to ngspice's VHDL interface or pass it bit values, so the block's outputs would never change. VHDL testbench runs still work with this GHDL"
            )));
        }
        Ok((program, generator))
    }

    /// This GHDL when it uses LLVM, else a working `ghdl-llvm` beside it or on the `PATH`.
    fn llvm_ghdl(&self) -> Result<(PathBuf, String), HdlError> {
        let generator = code_generator(&self.ghdl)?;
        if generator.contains("llvm") {
            let program = if self.ghdl.is_absolute() {
                self.ghdl.clone()
            } else {
                self.ghdl
                    .to_str()
                    .and_then(cosim::on_path)
                    .unwrap_or_else(|| self.ghdl.clone())
            };
            return Ok((program, generator));
        }
        let here = if self.ghdl.is_absolute() {
            Some(self.ghdl.clone())
        } else {
            self.ghdl.to_str().and_then(cosim::on_path)
        };
        // Beside the GHDL found, then beside each link it leads through and the real program.
        let llvm = here
            .as_deref()
            .map(ferroschem_files::link_chain)
            .unwrap_or_default()
            .iter()
            .filter_map(|place| place.parent())
            .flat_map(|dir| [dir.join("ghdl-llvm"), dir.join("ghdl-llvm.exe")])
            .find(|p| p.is_file())
            .or_else(|| cosim::on_path("ghdl-llvm"));
        if let Some(other) = llvm
            && let Ok(g) = code_generator(&other)
            && g.contains("llvm")
            && analyses(&other)
        {
            return Ok((other, g));
        }
        Err(HdlError::NotSupported(format!(
            "VHDL blocks need GHDL with a working LLVM code generator (ghdl-llvm); the GHDL found uses {generator}, which cannot build the library ngspice loads"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BitOrder, BitOrders, bit_orders, bit_probe_deck, reversed_bits, runs_inside_ngspice,
    };

    #[test]
    fn only_ghdl_5_or_newer_hosts_a_block_in_ngspice() {
        assert!(!runs_inside_ngspice("4.1.0"));
        assert!(runs_inside_ngspice("5.0.1"));
        assert!(runs_inside_ngspice("6.0.0-dev"));
        assert!(!runs_inside_ngspice("unknown"));
    }

    #[test]
    fn the_bit_check_reads_ngspice_measurements() {
        let log = "Measurements for Transient Analysis\n\nferro_out_msb       =  0.000000e+00\n\
                   ferro_out_lsb       =  1.000000e+00\nferro_in_msb = 0.0e+00\nferro_in_lsb = 1.0e+00\n";
        let written = BitOrders {
            inputs: BitOrder::Written,
            outputs: BitOrder::Written,
        };
        assert_eq!(bit_orders(log), Some(written));
        let reversed = "ferro_out_msb = 1\nferro_out_lsb = 0\nferro_in_msb = 1\nferro_in_lsb = 0\n";
        let both = BitOrders {
            inputs: BitOrder::Reversed,
            outputs: BitOrder::Reversed,
        };
        assert_eq!(bit_orders(reversed), Some(both));
        let stuck = "ferro_out_msb = 0\nferro_out_lsb = 0\nferro_in_msb = 0\nferro_in_lsb = 1\n";
        assert_eq!(bit_orders(stuck).map(|o| o.outputs), Some(BitOrder::Stuck));
        assert_eq!(bit_orders("ferro_out_lsb = 1\n"), None);
    }

    #[test]
    fn a_reversed_ghdl_gets_its_buses_reversed_and_a_broken_one_is_refused() {
        let written = BitOrders {
            inputs: BitOrder::Written,
            outputs: BitOrder::Written,
        };
        assert_eq!(reversed_bits(written, "5.0.1"), Ok([false; 3]));
        let reversed = BitOrders {
            inputs: BitOrder::Reversed,
            outputs: BitOrder::Reversed,
        };
        assert_eq!(reversed_bits(reversed, "5.1.1"), Ok([true; 3]));
        let outputs_only = BitOrders {
            inputs: BitOrder::Written,
            outputs: BitOrder::Reversed,
        };
        assert_eq!(
            reversed_bits(outputs_only, "7.0.0-dev"),
            Ok([false, true, true])
        );
        let stuck = BitOrders {
            inputs: BitOrder::Written,
            outputs: BitOrder::Stuck,
        };
        let refusal = reversed_bits(stuck, "4.1.0").err().unwrap_or_default();
        assert!(
            refusal.contains("4.1.0") && refusal.contains("output"),
            "{refusal}"
        );
    }

    #[test]
    fn the_bit_check_writes_each_bus_high_bit_first() {
        let deck = bit_probe_deck("simulation=\"/c/ferro_bits.so\"");
        assert!(
            deck.contains("ablock [i_d a_1 a_0] [o_1 o_0 b0 b1] ferro_block"),
            "{deck}"
        );
        assert!(
            deck.contains("aadc [in in low] [i_d a_0 a_1] ferro_adc"),
            "{deck}"
        );
        assert!(
            deck.contains("d_cosim simulation=\"/c/ferro_bits.so\""),
            "{deck}"
        );
    }
}
