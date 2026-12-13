// SPDX-License-Identifier: GPL-3.0-or-later
use ferroschem_sim::osdi_fsym::*;
#[allow(unused_imports)]
use ferroschem_sim::*;
use ferroschem_sim::{SimError, parse_veriloga_module};

#[test]
fn computes_known_sha256_vectors_and_generates_osdi_fsym() -> Result<(), SimError> {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    let src = r#"
module va_res(p, m);
  inout p, m;
  electrical p, m;
  parameter real r = 1k;
  parameter real tc1 = 0.0;
  analog I(p, m) <+ V(p, m) / r;
endmodule
"#;
    let m = parse_veriloga_module(src)?;
    let fsym = generate_osdi_fsym(&m, Some("/cache/va_res.osdi"));
    assert!(fsym.contains("(prop \"type\" \"osdi\")"));
    assert!(fsym.contains("(prop \"format\" \"@name @pinlist @model\")"));
    assert!(fsym.contains("(prop \"device_model\" \".model @model va_res r=@r tc1=@tc1\")"));
    assert!(fsym.contains("(prop \"osdi_lib\" \"/cache/va_res.osdi\")"));
    assert!(fsym.contains("(pin \"p\" (dir inout)"));
    assert!(fsym.contains("(pin \"m\" (dir inout)"));
    Ok(())
}
