// SPDX-License-Identifier: GPL-3.0-or-later
use lunarschem_core::SymbolResolver;
use serde_json::json;

use super::*;
use crate::LibraryProvider;
use crate::library::catalog::PdkEnvironment;

#[derive(Debug)]
struct MockProvider {
    libs: Vec<LibraryInfo>,
    entries: Vec<CatalogEntry>,
    sym_text: String,
}

impl LibraryProvider for MockProvider {
    fn libraries(&self) -> &[LibraryInfo] {
        &self.libs
    }

    fn entries(&self) -> &[CatalogEntry] {
        &self.entries
    }

    fn load_symbol(&self, symbol_ref: &str) -> Result<Option<(String, Symbol)>, String> {
        if symbol_ref == "sky130_fd_pr/nfet_01v8.sym" || symbol_ref == "nfet_01v8.sym" {
            let sym = lunarschem_format::parse_symbol(&self.sym_text)
                .map_err(|e| format!("parse error: {e}"))?;
            return Ok(Some(("sky130_fd_pr/nfet_01v8.sym".to_owned(), sym)));
        }
        Ok(None)
    }

    fn pdk_environment(&self) -> PdkEnvironment {
        PdkEnvironment::default()
    }
}

#[test]
fn lib_commands_list_search_inspect_with_precedence_and_png() -> Result<(), EngineError> {
    let mut s = Session::new();

    // 1. Default session exposes built-in passives (fundamentals + starter switch).
    let list = s.execute("lib.list", &json!({ "category": "passives" }))?;
    assert_eq!(list["total"].as_u64(), Some(8));

    // 2. Search ranks exact name matches first.
    let search = s.execute("lib.search", &json!({ "query": "res" }))?;
    let first_id = search["items"][0]["id"].as_str();
    assert_eq!(first_id, Some("devices/res.sym"));
    let no_pdk = s.execute("lib.search", &json!({ "query": "res", "kind": "pdk" }))?;
    assert_eq!(no_pdk["total"].as_u64(), Some(0), "{no_pdk}");
    let unknown = json!({ "query": "res", "kind": "nope" });
    assert!(s.execute("lib.search", &unknown).is_err());

    // 3. Inspect returns pins, template_defaults, and optional PNG preview.
    let inspected = s.execute(
        "lib.inspect",
        &json!({ "id": "devices/res.sym", "render_png": true, "width": 128, "height": 128 }),
    )?;
    assert_eq!(inspected["pin_count"].as_u64(), Some(2));
    assert_eq!(inspected["template_defaults"]["value"].as_str(), Some("1k"));
    assert!(
        inspected["png_base64"]
            .as_str()
            .is_some_and(|b64| !b64.is_empty())
    );

    // 4. Placing a built-in component without prior lib.register_symbol seeds template props.
    let placed = s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [0.0, 0.0] }),
    )?;
    assert_eq!(placed["name"].as_str(), Some("R1"));

    // 5. Attached provider loads lazily on inspect, and project symbols override both.
    s.set_library_provider(Some(std::sync::Arc::new(MockProvider {
        libs: vec![LibraryInfo {
            name: "sky130A".to_owned(),
            kind: LibraryKind::Pdk,
            root_path: None,
            symbol_count: 1,
            model_dirs: Vec::new(),
        }],
        entries: vec![CatalogEntry {
            id: "sky130_fd_pr/nfet_01v8.sym".to_owned(),
            name: "nfet_01v8".to_owned(),
            library: "sky130A".to_owned(),
            library_kind: LibraryKind::Pdk,
            category: "sky130_fd_pr".to_owned(),
            device_type: Some("nmos".to_owned()),
            description: "Sky130 1.8V NMOS".to_owned(),
            keywords: vec!["sky130".to_owned(), "nmos".to_owned()],
            pin_count: None,
        }],
        sym_text: "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=nmos\ntemplate=\"name=M1 model=nfet\"}\nV {}\nS {}\nE {}\nB 5 -2 -2 2 2 {name=D dir=inout}\n".to_owned(),
    })));

    let pdk_inspected = s.execute(
        "lib.inspect",
        &json!({ "id": "sky130_fd_pr/nfet_01v8.sym" }),
    )?;
    assert_eq!(pdk_inspected["pin_count"].as_u64(), Some(1));
    assert_eq!(pdk_inspected["library"].as_str(), Some("sky130A"));

    // Registering a project override wins in SessionResolver.
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/res.sym",
            "text": "(lunarschem_sym (version 1) (prop \"type\" \"resistor\") (prop \"description\" \"Project custom resistor\") (pin \"A\" (dir inout) (at 0 -10)))"
        }),
    )?;
    let resolved = s.resolver().resolve_symbol("devices/res.sym").cloned();
    assert_eq!(
        resolved.as_ref().map(|sym| sym.pins.len()),
        Some(1),
        "project symbol must override built-in fundamental"
    );
    Ok(())
}
