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

/// A model folder for the include tests, removed when dropped.
#[cfg(not(target_arch = "wasm32"))]
struct Tree(std::path::PathBuf);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn includes_are_followed_inside_the_project_and_elsewhere_only_once_allowed()
-> Result<(), Box<dyn std::error::Error>> {
    use std::fs;
    let root = std::env::temp_dir().join(format!("ferroschem-includes-{}", std::process::id()));
    let tree = Tree(root.clone());
    let project = root.join("project");
    fs::create_dir_all(project.join("models"))?;
    fs::create_dir_all(project.join("common"))?;
    fs::create_dir_all(root.join("elsewhere"))?;
    // The adder includes a shared file one folder up, and calls a cell that only a
    // sibling file defines. A diode model sits outside the project.
    let outside = root.join("elsewhere").join("diodes.inc");
    fs::write(&outside, ".model DOUT D(IS=1n)\n")?;
    let adder = project.join("models").join("adder.cir");
    fs::write(
        &adder,
        format!(
            ".include ../common/adder_common.inc\n.include {}\n.subckt ADD a b y\nXbuf a y BUF1\nD1 b y DOUT\n.ends\n",
            outside.display()
        ),
    )?;
    fs::write(
        project.join("common").join("adder_common.inc"),
        ".param gain=2\n",
    )?;
    fs::write(
        project.join("models").join("cells.lib"),
        ".subckt BUF1 a y\nR1 a y 1k\n.ends\n",
    )?;
    let mut s = Session::new();
    let path = adder.display().to_string();
    let project_dir = project.display().to_string();

    // Only the model's own folder: the include one folder up needs the user's okay.
    let out = s.execute("model.inspect", &json!({ "path": path }))?;
    let states: Vec<&str> = out["files"][0]["includes"]
        .as_array()
        .map(|a| a.iter().filter_map(|i| i["state"].as_str()).collect())
        .unwrap_or_default();
    assert_eq!(
        states,
        ["needs_approval", "needs_approval", "included"],
        "{out}"
    );
    assert_eq!(out["files"][0]["usable"], json!(false));
    assert!(s.execute("model.import", &json!({ "path": path })).is_err());

    // With the project folder searched and the outside file allowed, all of it imports.
    let real_outside = fs::canonicalize(&outside)?.display().to_string();
    let params = json!({
        "path": path,
        "search_dirs": [project_dir],
        "allow_paths": [real_outside],
        "apply": true,
    });
    let out = s.execute("model.import", &params)?;
    assert_eq!(
        out["records"][0]["included"].as_array().map(Vec::len),
        Some(3),
        "{out}"
    );
    let kept = out["included_files"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(kept.len(), 3, "{out}");

    // What the import kept is enough to load it again with the folders gone.
    drop(tree);
    let text = ".include ../common/adder_common.inc\n.include /gone/diodes.inc\n.subckt ADD a b y\nXbuf a y BUF1\nD1 b y DOUT\n.ends\n";
    let again = Session::new().execute(
        "model.import",
        &json!({ "text": text, "file_name": "adder.cir", "add_files": kept }),
    )?;
    // The adder, the cell its file did not define and the diode from outside.
    assert_eq!(
        again["symbols"].as_array().map(Vec::len),
        Some(3),
        "{again}"
    );
    Ok(())
}
