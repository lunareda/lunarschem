// SPDX-License-Identifier: GPL-3.0-or-later
//! `xschemrc` loader, canonical [`ProjectConfig`] extraction, and `xschemrc -> lunarschem.toml` migration.

use crate::ScriptError;
use crate::confined::ConfinedVfs;
use crate::host::{NoopHost, ScriptHost, ScriptVfs};
use crate::project::ProjectConfig;

use super::builtins::parse_tcl_list;
use super::eval::TclInterp;
use crate::paths::{library_folders, path_dirname};

const KNOWN_PDK_VARS: &[&str] = &[
    "PDK_ROOT",
    "PDK",
    "SKYWATER_MODELS",
    "SKYWATER_STDCELLS",
    "MODELS_NGSPICE",
    "SG13G2_MODELS",
    "GF180MCU_MODELS",
    "180MCU_MODELS",
    "IHP_MODELS",
    "XSCHEM_SHAREDIR",
];

/// Evaluate `rc_path` (`xschemrc`) in `interp` and extract a canonical [`ProjectConfig`].
pub fn load_xschemrc(
    interp: &mut TclInterp,
    rc_path: &str,
    vfs: &dyn ScriptVfs,
    host: &mut dyn ScriptHost,
) -> Result<ProjectConfig, ScriptError> {
    let mut folders = vec![path_dirname(&rc_path.replace('\\', "/"))];
    folders.extend(
        ["PDK_ROOT", "XSCHEM_SHAREDIR"]
            .iter()
            .filter_map(|n| vfs.env_var(n)),
    );
    let vfs = &ConfinedVfs::for_config(vfs, folders);
    seed_xschem_defaults(interp, rc_path, vfs);

    let src = vfs.read_to_string(rc_path, interp.limits.max_script_bytes)?;
    let prev_script = std::mem::replace(&mut interp.current_script, rc_path.to_owned());
    let eval_res = interp.eval(&src, vfs, host);
    interp.current_script = prev_script;
    if let Err(err) = eval_res {
        if let Some((_, inferred_pdk)) = infer_pdk_from_rc_path(rc_path)
            && let Some(env_pdk) = vfs.env_var("PDK")
            && !env_pdk.is_empty()
            && env_pdk != inferred_pdk
        {
            return Err(ScriptError::Eval(format!(
                "{err} (hint: env PDK='{env_pdk}' does not match rcfile PDK '{inferred_pdk}'; try setting PDK={inferred_pdk})"
            )));
        }
        return Err(err);
    }

    Ok(extract_project_config(interp, vfs))
}

/// Convert an `xschemrc` file into a clean `lunarschem.toml` string.
pub fn migrate_xschemrc_to_toml(rc_path: &str, vfs: &dyn ScriptVfs) -> Result<String, ScriptError> {
    let mut interp = TclInterp::default();
    let mut host = NoopHost;
    let cfg = load_xschemrc(&mut interp, rc_path, vfs, &mut host)?;
    cfg.to_toml()
}

fn seed_xschem_defaults(interp: &mut TclInterp, rc_path: &str, vfs: &dyn ScriptVfs) {
    let home = vfs.env_var("HOME").unwrap_or_else(|| "/tmp".to_owned());
    interp.set_var("env", Some("HOME"), home.clone());
    if interp.get_global("USER_CONF_DIR").is_none() {
        let conf = vfs
            .env_var("USER_CONF_DIR")
            .unwrap_or_else(|| format!("{home}/.xschem"));
        interp.set_global("USER_CONF_DIR", conf);
    }
    if interp.get_global("XSCHEM_SHAREDIR").is_none() {
        let sharedir = vfs
            .env_var("XSCHEM_SHAREDIR")
            .unwrap_or_else(|| "/usr/share/xschem".to_owned());
        interp.set_global("XSCHEM_SHAREDIR", sharedir);
    }
    if interp.get_var("env", Some("PWD"), vfs).is_none() {
        interp.set_var("env", Some("PWD"), vfs.current_dir());
    }

    // Seed PDK_ROOT / PDK from environment or infer from `<root>/<pdk>/libs.tech/xschem/xschemrc`.
    let inferred = infer_pdk_from_rc_path(rc_path);
    if let Some(pdk_root) = vfs.env_var("PDK_ROOT")
        && !pdk_root.is_empty()
    {
        interp.set_global("PDK_ROOT", pdk_root.clone());
        interp.set_var("env", Some("PDK_ROOT"), pdk_root);
    } else if let Some((root, _)) = &inferred
        && interp.get_global("PDK_ROOT").is_none()
    {
        interp.set_global("PDK_ROOT", root.clone());
        interp.set_var("env", Some("PDK_ROOT"), root.clone());
    }
    if let Some(pdk) = vfs.env_var("PDK")
        && !pdk.is_empty()
    {
        interp.set_global("PDK", pdk.clone());
        interp.set_var("env", Some("PDK"), pdk);
    } else if let Some((_, pdk)) = inferred
        && interp.get_global("PDK").is_none()
    {
        interp.set_global("PDK", pdk.clone());
        interp.set_var("env", Some("PDK"), pdk);
    }
}

fn infer_pdk_from_rc_path(rc_path: &str) -> Option<(String, String)> {
    let norm = rc_path.replace('\\', "/");
    let prefix = norm.strip_suffix("/libs.tech/xschem/xschemrc")?;
    let (root, pdk) = prefix.rsplit_once('/')?;
    if root.is_empty() || pdk.is_empty() {
        return None;
    }
    Some((root.to_owned(), pdk.to_owned()))
}

fn extract_project_config(interp: &TclInterp, vfs: &dyn ScriptVfs) -> ProjectConfig {
    let mut cfg = ProjectConfig::default();

    if let Some(lib_path) = interp.get_global("XSCHEM_LIBRARY_PATH") {
        for seg in library_folders(lib_path) {
            let trimmed = seg.trim();
            if !trimmed.is_empty() && !cfg.libraries.search_paths.iter().any(|p| p == trimmed) {
                cfg.libraries.search_paths.push(trimmed.to_owned());
            }
        }
    }

    if let Some(dircolor) = interp.get_global_array("dircolor") {
        for (pat, color) in dircolor {
            cfg.libraries.dir_colors.insert(pat.clone(), color.clone());
        }
    }

    if let Some(libs_raw) = interp.get_global("xschem_libs")
        && let Ok(items) = parse_tcl_list(libs_raw)
    {
        cfg.libraries.exclude_netlist = items;
    }

    if let Some(start_win) = interp.get_global("XSCHEM_START_WINDOW")
        && !start_win.trim().is_empty()
    {
        cfg.project.start_window = Some(start_win.trim().to_owned());
    }

    if let Some(ndir) = interp.get_global("netlist_dir")
        && !ndir.trim().is_empty()
    {
        cfg.netlist.netlist_dir = Some(ndir.trim().to_owned());
    }

    if let Some(local_ndir) = interp.get_global("local_netlist_dir") {
        match local_ndir.trim() {
            "1" | "true" => cfg.netlist.local_netlist_dir = Some(true),
            "0" | "false" => cfg.netlist.local_netlist_dir = Some(false),
            _ => {}
        }
    }

    if let Some(bus_rep) = interp.get_global("bus_replacement_char")
        && !bus_rep.is_empty()
    {
        cfg.netlist.bus_replacement_char = Some(bus_rep.to_owned());
    }

    if let Some(pdk_name) = interp.get_global("PDK")
        && !pdk_name.trim().is_empty()
    {
        cfg.pdk.name = Some(pdk_name.trim().to_owned());
    }
    if let Some(pdk_root) = interp.get_global("PDK_ROOT")
        && !pdk_root.trim().is_empty()
    {
        cfg.pdk.root = Some(pdk_root.trim().to_owned());
    }

    for &var in KNOWN_PDK_VARS {
        if let Some(val) = interp
            .get_var(var, None, vfs)
            .filter(|v| !v.trim().is_empty())
        {
            cfg.pdk.vars.insert(var.to_owned(), val);
        }
    }

    cfg
}
