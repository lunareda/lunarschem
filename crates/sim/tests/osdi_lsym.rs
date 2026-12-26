// SPDX-License-Identifier: GPL-3.0-or-later
use lunarschem_sim::osdi_lsym::*;
#[allow(unused_imports)]
use lunarschem_sim::*;
use lunarschem_sim::{SimError, parse_veriloga_module};

#[test]
fn computes_known_sha256_vectors_and_generates_osdi_lsym() -> Result<(), SimError> {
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
    let lsym = generate_osdi_lsym(&m, Some("/cache/va_res.osdi"));
    assert!(lsym.contains("(prop \"type\" \"osdi\")"));
    assert!(lsym.contains("(prop \"format\" \"@name @pinlist @model\")"));
    assert!(lsym.contains("(prop \"device_model\" \".model @model va_res r=@r tc1=@tc1\")"));
    assert!(lsym.contains("(prop \"osdi_lib\" \"/cache/va_res.osdi\")"));
    assert!(lsym.contains("(pin \"p\" (dir inout)"));
    assert!(lsym.contains("(pin \"m\" (dir inout)"));
    Ok(())
}
