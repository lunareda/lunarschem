// SPDX-License-Identifier: GPL-3.0-or-later
use ferrolayout::Layout;
use serde_json::json;

use super::*;
use crate::native_tool_host;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

/// A folder with a PDK, removed at the end.
struct Pdks(std::path::PathBuf);

impl Pdks {
    fn new() -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("ferroschem-cells-{}", std::process::id()));
        let gds = dir.join("sky130A/libs.ref/hd/gds");
        std::fs::create_dir_all(&gds)?;
        std::fs::create_dir_all(dir.join("sky130A/libs.tech"))?;
        let pdks = Self(dir);
        let mut layout = Layout::new("hd", 0.001)?;
        layout.create_cell("inv_1")?;
        std::fs::write(
            gds.join("hd.gds"),
            write_gds(&layout, &WriteOptions::default())?,
        )?;
        std::fs::write(gds.join("bad.gds"), b"no layout")?;
        Ok(pdks)
    }
}

impl Drop for Pdks {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The bridge reads the folder, the browser's session places the cell, and no folder is ever told.
#[test]
fn a_browser_places_a_library_cell_that_the_bridge_reads() -> Result {
    let pdks = Pdks::new()?;
    let root = pdks.0.to_string_lossy().into_owned();
    let host = native_tool_host();
    let there = CellLibraries::new(Arc::new(native_tool_host()));
    let ask = |request: &str| {
        let answer = answer_remote_cells(&there, &host, Some(&root), request.as_bytes());
        let text = answer
            .as_ref()
            .map_or_else(Clone::clone, ToString::to_string);
        let folder = root.rsplit(['/', '\\']).next().unwrap_or(&root);
        assert!(!text.contains(folder), "{text}");
        answer.map(|a| a.to_string())
    };

    let here = Arc::new(CellLibraries::default());
    let list = ask(&remote_cells_request("sky130A", None, None))?;
    take_remote_libraries(&here, "sky130A", &list)?;
    let cell = ask(&remote_cells_request(
        "sky130A",
        None,
        Some(("hd", "inv_1")),
    ))?;
    take_remote_cell(&here, "hd", "inv_1", &cell)?;
    assert!(ask(&remote_cells_request("gf180mcu", None, None)).is_err());
    // A path is no library, though the file is there.
    let path = format!("{root}/sky130A/libs.ref/hd/gds/hd.gds");
    let by_path = remote_cells_request("sky130A", None, Some((&path, "inv_1")));
    assert!(answer_remote_cells(&there, &host, Some(&root), by_path.as_bytes()).is_err());

    let mut session = Session::new();
    session.set_cell_files(Some(here));
    session.execute("layout.new", &json!({ "pdk": "sky130A" }))?;
    let found = session.execute("layout.library.find", &json!({ "query": "inv" }))?;
    assert_eq!(found["cells"][0]["from"], "hd");
    let params = json!({ "of": "inv_1", "from": "hd", "at": [0, 0] });
    let placed = session.execute("layout.instance.add", &params)?;
    assert_eq!(placed["copied"], json!(["inv_1"]));
    Ok(())
}
