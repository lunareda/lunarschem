// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn the_reason_comes_before_the_start_up_noise() {
    let raw = "ngspice exited with code 1 without readable .raw (missing file)\n\
               Error: /proc/meminfo: No such file or directory\n\
               Note: No compatibility mode selected!\n\
               Circuit: rc lowpass\n\
               Error: TSTEP is invalid\n\
               ngspice stopped";
    let summary = failure_summary(raw);
    let mut lines = summary.lines();
    assert_eq!(lines.next(), Some("Error: TSTEP is invalid"));
    assert!(summary.contains("exited with code 1"));
    assert!(!summary.contains("meminfo"));

    // A local bridge words the first line its own way, and the simulator
    // points at the line before it gives the reason.
    let raw = "simulation execution failed: ngspice exited with code 1 without readable .raw \
               (cannot open /tmp/run/out.raw: No such file or directory)\n\
               Note: No compatibility mode selected!\n\
               Error: fopen('/proc/%d/statm') failed\n\
               Error on line 7 or its substitute:\n\
               .tran 0 40u\n\
               TSTEP is invalid, must be greater than zero.\n\
               Simulation interrupted due to error!\n\
               Error: circuit not parsed.";
    let summary = failure_summary(raw);
    let mut lines = summary.lines();
    assert_eq!(
        lines.next(),
        Some("TSTEP is invalid, must be greater than zero.")
    );
    assert!(summary.contains("(ngspice exited with code 1 without readable .raw)"));
    assert!(!summary.contains("/tmp/run"));
    assert!(!summary.contains("statm"));
}

#[test]
fn missing_model_errors_include_actionable_hint() {
    let raw = "ngspice exited with code 1\n\
               Error on line 4 or its substitute:\n\
               m1 out in 0 0 my_missing_mos\n\
               unable to find definition of model my_missing_mos";
    let summary = failure_summary(raw);
    assert!(summary.contains("unable to find definition of model my_missing_mos"));
    assert!(summary.contains("starter library"));
    let no_pdk = failure_summary("Error: Cannot read environmental variable PDK_ROOT\n");
    assert!(no_pdk.contains("Hint: this sheet needs a process design kit"));
}

#[test]
fn compiled_models_of_another_system_are_named_as_the_reason() {
    let summary = failure_summary(
        "ngspice exited with code 1 without readable .raw\n\
         Error opening osdi lib \"/pdk/psp103.osdi\": dlopen(/pdk/psp103.osdi, 0x0006): tried: \
         '/pdk/psp103.osdi' (slice is not valid mach-o file)\n\
         Unknown model type psp103va - ignored",
    );
    assert!(summary.contains("built for another system"), "{summary}");
    assert!(!summary.contains("dlopen") && !summary.contains("starter library"));
}

/// The line with the command was shown in place of the mistake in the Verilog.
#[test]
fn a_block_that_does_not_build_shows_the_mistake_in_its_source() {
    let summary = failure_summary(
        "invalid parameters: digital block `div2` could not be built: Verilator (vlnggen) did not build `div2`:\n\
         $ /opt/ngspice/bin/ngspice -b vlnggen --top-module div2 -Wno-fatal -Irtl rtl/div2.v\n\
         ngspice-47 done\n\
         %Error: rtl/div2.v:4:1: syntax error, unexpected endmodule\n",
    );
    assert!(
        summary.contains("rtl/div2.v:4:1: syntax error"),
        "{summary}"
    );
    assert!(!summary.contains("$ "), "{summary}");
}
