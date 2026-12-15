// SPDX-License-Identifier: GPL-3.0-or-later
use serde_json::json;

use crate::{EngineError, Session};

const SECTIONS: &str = "* two corners\n.lib typ\n.model DQ D(IS=1n)\n.endl typ\n.lib slow\n.model DQ D(IS=2n)\n.endl slow\n";

#[test]
fn several_lib_sections_need_a_choice_and_keep_only_one() -> Result<(), EngineError> {
    let mut s = Session::new();
    let err = s.execute("model.convert", &json!({ "text": SECTIONS }));
    assert!(matches!(err, Err(EngineError::InvalidParams(m)) if m.contains("typ, slow")));
    let out = s.execute(
        "model.convert",
        &json!({ "text": SECTIONS, "lib_section": "slow" }),
    )?;
    let text = out["text"].as_str().unwrap_or("");
    let live: Vec<&str> = text.lines().filter(|l| !l.starts_with('*')).collect();
    assert_eq!(live, [".model DQ D(IS=2n)"], "{text}");
    Ok(())
}

#[test]
fn refused_and_encrypted_files_never_import() {
    let mut s = Session::new();
    let bad = ".subckt a 1 2\nR1 1 2 1k\n.ends\n.control\nshell echo\n.endc\n";
    assert!(
        s.execute("model.import", &json!({ "text": bad, "apply": true }))
            .is_err()
    );
    assert!(s.library.symbol_names().is_empty());
}

#[test]
fn a_second_import_with_a_clashing_name_is_renamed() -> Result<(), EngineError> {
    let mut s = Session::new();
    s.execute(
        "model.import",
        &json!({ "text": ".model DQ D(IS=1n)\n", "library": "first", "apply": true }),
    )?;
    let r = s.execute(
        "model.import",
        &json!({ "text": ".model DQ D(IS=5n)\n", "library": "second", "apply": true }),
    )?;
    assert_eq!(r["records"][0]["model_name"], json!("second_DQ"));
    assert_eq!(r["records"][0]["original_name"], json!("DQ"));
    let sym = s
        .library
        .symbol_names()
        .into_iter()
        .find(|n| n.contains("second"))
        .unwrap_or_default()
        .to_owned();
    assert_eq!(sym, "downloaded/second/second_DQ.sym");
    Ok(())
}
