// SPDX-License-Identifier: GPL-3.0-or-later
use ferroschem_sim::veriloga::*;
#[allow(unused_imports)]
use ferroschem_sim::*;

const SAMPLE_VA: &str = r#"
// Ideal Verilog-A resistor with optional temperature coefficient
`include "disciplines.vams"

module va_res(p, m);
  inout p, m;
  electrical p, m;
  /* multi-line
 comment */
  parameter real r = 1k from (0:inf);
  parameter real tc1 = 0.0;
  analog begin
I(p, m) <+ V(p, m) / (r * (1.0 + tc1 * ($temperature - 300.15)));
  end
endmodule
"#;

#[test]
fn parses_non_ansi_and_ansi_veriloga_modules() -> Result<(), SimError> {
    let m1 = parse_veriloga_module(SAMPLE_VA)?;
    assert_eq!(m1.name, "va_res");
    assert_eq!(m1.ports.len(), 2);
    assert_eq!(m1.ports[0].name, "p");
    assert_eq!(m1.ports[0].dir, VerilogAPortDir::InOut);
    assert_eq!(m1.ports[0].discipline, "electrical");
    assert_eq!(m1.params.len(), 2);
    assert_eq!(m1.params[0].name, "r");
    assert_eq!(m1.params[0].default, "1k");
    assert_eq!(m1.params[1].name, "tc1");
    assert_eq!(m1.params[1].default, "0.0");

    let ansi_va = r#"
module va_amp #(parameter real gain = 25.0) (input electrical inp, inm, output electrical outp);
  analog V(outp) <+ gain * V(inp, inm);
endmodule
"#;
    let m2 = parse_veriloga_module(ansi_va)?;
    assert_eq!(m2.name, "va_amp");
    assert_eq!(m2.ports.len(), 3);
    assert_eq!(m2.ports[0].dir, VerilogAPortDir::In);
    assert_eq!(m2.ports[1].dir, VerilogAPortDir::In);
    assert_eq!(m2.ports[2].dir, VerilogAPortDir::Out);
    assert_eq!(m2.params.len(), 1);
    assert_eq!(m2.params[0].name, "gain");
    assert_eq!(m2.params[0].default, "25.0");
    Ok(())
}

#[test]
fn rejects_hostile_veriloga_inputs() {
    assert!(matches!(
        parse_veriloga_module("module bad(p); inout p; \0 endmodule"),
        Err(SimError::UnsafeDeck(_))
    ));
    let huge = format!(
        "module big(p); inout p; // {}\nendmodule",
        "a".repeat(MAX_VERILOGA_BYTES)
    );
    assert!(matches!(
        parse_veriloga_module(&huge),
        Err(SimError::LimitExceeded(_))
    ));
    assert!(matches!(
        parse_veriloga_module("module missing_end(p); inout p;"),
        Err(SimError::InvalidConfig(_))
    ));
}
