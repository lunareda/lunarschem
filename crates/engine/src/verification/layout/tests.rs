// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

/// A `.mag` design served from memory.
#[derive(Debug)]
struct MemoryHost;

impl ToolHost for MemoryHost {
    fn read_file(&self, path: &str, _max: usize) -> Result<Vec<u8>, VerifyError> {
        match path {
            "/d/top.mag" => Ok(b"magic\ntech sky130A\n<< metal1 >>\nrect 0 0 100 200\n\
                use sub  sub_0\ntransform 1 0 100 0 1 0\nbox 0 0 10 10\n<< end >>\n"
                .to_vec()),
            "/d/sub.mag" => {
                Ok(b"magic\ntech sky130A\n<< poly >>\nrect 0 0 10 10\n<< end >>\n".to_vec())
            }
            _ => Err(VerifyError::File {
                path: path.to_owned(),
                reason: "no such file".to_owned(),
            }),
        }
    }
    fn resolve(&self, path: &str) -> Option<String> {
        path.starts_with("/d/").then(|| path.to_owned())
    }
    fn list_dir(&self, _path: &str) -> Vec<String> {
        Vec::new()
    }
    fn var(&self, _name: &str) -> Option<String> {
        None
    }
    fn run(
        &self,
        _request: &lunarlayout_verify::ToolRequest,
    ) -> Result<lunarlayout_verify::ToolOutput, VerifyError> {
        Err(VerifyError::ToolMissing("no tools here".to_owned()))
    }
}

#[test]
fn a_layout_loads_next_to_the_document_and_draws() -> Result<(), EngineError> {
    let mut s = Session::new();
    assert!(!s.is_enabled("layout.inspect"));
    // Without a host there is an error to show, not a crash.
    assert!(
        s.execute("layout.load", &json!({ "path": "/d/top.mag" }))
            .is_err()
    );

    s.set_tool_host(Some(Arc::new(MemoryHost)));
    let history = s.history().len();
    let info = s.execute("layout.load", &json!({ "path": "/d/top.mag" }))?;
    assert_eq!(info.get("bbox_um"), Some(&json!([0.0, 0.0, 1.1, 2.0])));
    assert_eq!(info.get("cell_count"), Some(&json!(2)));
    assert_eq!(s.history().len(), history, "loading a layout is no edit");

    let svg = s.execute(
        "layout.render",
        &json!({ "format": "svg", "layers": ["poly"] }),
    )?;
    assert_eq!(svg.get("items"), Some(&json!(1)));
    for bad in [
        json!({ "view": [0, 0, 0, 0] }),
        json!({ "width": 0 }),
        json!({ "width": 4_000_000_000u32 }),
        json!({ "cell": "nope" }),
    ] {
        assert!(s.execute("layout.render", &bad).is_err(), "{bad}");
    }
    s.execute("layout.close", &Value::Null)?;
    assert!(s.execute("layout.render", &Value::Null).is_err());
    Ok(())
}
