// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding the rule files of an installed PDK.
//!
//! Open PDKs share one folder layout: `<root>/<name>/libs.tech/<tool>/..` for rules and
//! `<root>/<name>/libs.ref/<library>/..` for ready-made cells. Magic and Netgen files follow a naming
//! rule; KLayout decks do not, so the known places are listed.

use serde::Serialize;

use crate::{ToolHost, VerifyError};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pdk {
    pub name: String,
    /// The folder that holds the PDK's own folder; tools know it as `PDK_ROOT`.
    pub root: String,
    /// Magic's technology name, which a `.mag` file repeats in its `tech` line.
    pub tech: String,
    /// Magic's lambda in micrometres.
    pub lambda_um: f64,
    pub magic_rc: Option<String>,
    pub netgen_setup: Option<String>,
    pub klayout_drc: Option<String>,
    pub klayout_lvs: Option<String>,
    /// KLayout layer names and colours.
    pub layer_properties: Option<String>,
    /// Folders with the `.mag` files of the PDK's own cells.
    pub mag_dirs: Vec<String>,
    /// SPICE files with the contents of the PDK's cells, such as logic gates; not its device models.
    pub cell_netlists: Vec<String>,
}

/// The folder of the PDKs, `root` or `$PDK_ROOT`, and the names of those installed there.
///
/// # Errors
/// [`VerifyError::Invalid`] when there is no such folder.
pub fn installed_pdks(
    host: &dyn ToolHost,
    root: Option<&str>,
) -> Result<(String, Vec<String>), VerifyError> {
    let root = root
        .map(str::to_owned)
        .or_else(|| host.var("PDK_ROOT"))
        .ok_or_else(|| {
            VerifyError::Invalid("no PDK folder: set PDK_ROOT or pass `pdk_root`".to_owned())
        })?;
    let root = host
        .resolve(&root)
        .ok_or_else(|| VerifyError::Invalid(format!("PDK folder `{root}` does not exist")))?;
    let installed = host
        .list_dir(&root)
        .into_iter()
        .filter(|n| host.resolve(&format!("{root}/{n}/libs.tech")).is_some())
        .collect();
    Ok((root, installed))
}

/// Find PDK `name`, or `$PDK`, or the only one installed, under `root` or `$PDK_ROOT`.
///
/// # Errors
/// [`VerifyError::Invalid`] says what is missing and which PDKs there are.
pub fn find_pdk(
    host: &dyn ToolHost,
    name: Option<&str>,
    root: Option<&str>,
) -> Result<Pdk, VerifyError> {
    let (root, installed) = installed_pdks(host, root)?;
    let name = match name.map(str::to_owned).or_else(|| host.var("PDK")) {
        Some(n) => n,
        None => match installed.as_slice() {
            [only] => only.clone(),
            _ => {
                return Err(VerifyError::Invalid(format!(
                    "which PDK? pass `pdk`; installed in `{root}`: {}",
                    list(&installed)
                )));
            }
        },
    };
    if !installed.contains(&name) {
        return Err(VerifyError::Invalid(format!(
            "PDK `{name}` is not in `{root}`; installed: {}",
            list(&installed)
        )));
    }

    let base = format!("{root}/{name}");
    let tech = format!("{base}/libs.tech");
    let first = |candidates: &[String]| {
        candidates
            .iter()
            .find_map(|c| host.resolve(&format!("{tech}/{c}")))
    };
    let family = if name.starts_with("gf180mcu") {
        "gf180mcu"
    } else if name.starts_with("sky130") {
        "sky130"
    } else if name.contains("sg13g2") {
        "sg13g2"
    } else {
        name.as_str()
    };
    let mag_dirs = host
        .list_dir(&format!("{base}/libs.ref"))
        .iter()
        .filter_map(|lib| host.resolve(&format!("{base}/libs.ref/{lib}/mag")))
        .collect();
    let cell_netlists = host
        .list_dir(&format!("{base}/libs.ref"))
        .iter()
        .filter(|lib| !lib.ends_with("_pr"))
        .flat_map(|lib| {
            let dir = format!("{base}/libs.ref/{lib}/spice");
            let mut files: Vec<String> = host
                .list_dir(&dir)
                .into_iter()
                .filter(|f| f.ends_with(".spice"))
                .map(|f| format!("{dir}/{f}"))
                .collect();
            files.sort();
            files
        })
        .collect();
    Ok(Pdk {
        cell_netlists,
        magic_rc: first(&[format!("magic/{name}.magicrc")]),
        netgen_setup: first(&[
            format!("netgen/{name}_setup.tcl"),
            "netgen/setup.tcl".to_owned(),
        ]),
        klayout_drc: first(&[
            format!("klayout/drc/{name}_mr.drc"),
            format!("klayout/drc/{name}.drc"),
            format!("klayout/tech/drc/{name}.drc"),
            format!("klayout/tech/drc/{family}.drc"),
        ]),
        klayout_lvs: first(&[
            format!("klayout/lvs/{family}.lvs"),
            format!("klayout/tech/lvs/{family}.lvs"),
        ]),
        layer_properties: first(&[
            format!("klayout/tech/{name}.lyp"),
            format!("klayout/tech/{family}.lyp"),
        ]),
        lambda_um: if family == "gf180mcu" { 0.05 } else { 0.01 },
        tech: name.clone(),
        mag_dirs,
        name,
        root,
    })
}

fn list(names: &[String]) -> String {
    if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    }
}
