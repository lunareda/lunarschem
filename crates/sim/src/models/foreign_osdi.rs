// SPDX-License-Identifier: GPL-3.0-or-later
//! A PDK's compiled models that were built for another system.
//!
//! An installed PDK may hold `.osdi` files of Linux on a Mac, or the other way round, which
//! ngspice cannot load. [`load_from_source`] compiles the Verilog-A sources the PDK ships, once,
//! into LunarSchem's cache, and has the start-up file load those. The PDK is not changed.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::openvaf::{OpenVafCompiler, OpenVafConfig};

/// Whether `head` starts a shared library this system can load.
fn loads_here(head: [u8; 4]) -> bool {
    if cfg!(target_os = "macos") {
        matches!(head, [0xcf, 0xfa, 0xed, 0xfe] | [0xca, 0xfe, 0xba, 0xbe])
    } else if cfg!(target_os = "windows") {
        head.starts_with(b"MZ")
    } else {
        head == *b"\x7fELF"
    }
}

fn is_foreign(path: &Path) -> bool {
    let mut head = [0; 4];
    fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && !loads_here(head)
}

/// The source of `osdi` in the `verilog-a` folder beside the PDK's ngspice files.
fn source_of(osdi: &Path) -> Option<PathBuf> {
    let name = format!("{}.va", osdi.file_stem()?.to_str()?);
    let sources = osdi.parent()?.parent()?.parent()?.join("verilog-a");
    fs::read_dir(sources)
        .ok()?
        .filter_map(|folder| Some(folder.ok()?.path().join(&name)))
        .find(|path| path.is_file())
}

/// `spiceinit` with each `osdi` line that names a library of another system naming one compiled
/// here, and what was done or could not be, for the log. `None` when every library can be loaded.
pub fn load_from_source(
    spiceinit: &str,
    var: impl Fn(&str) -> Option<String>,
    compiler: &OpenVafConfig,
) -> Option<(String, Vec<String>)> {
    let root = var("PDK_ROOT").unwrap_or_default();
    let pdk = var("PDK").unwrap_or_default();
    let mut notes = Vec::new();
    let lines: Vec<String> = spiceinit
        .lines()
        .map(|line| {
            let mut words = line.split_whitespace();
            let command = words.next().unwrap_or("");
            if command != "osdi" && command != "pre_osdi" {
                return line.to_owned();
            }
            let path = words.collect::<Vec<_>>().join(" ");
            let path = path.trim_matches(['"', '\'']);
            let path = path.replace("$PDK_ROOT", &root).replace("$PDK", &pdk);
            let path = PathBuf::from(path);
            if !is_foreign(&path) {
                return line.to_owned();
            }
            let compiled = source_of(&path)
                .map(|source| OpenVafCompiler::with_config(compiler.clone()).compile_file(&source));
            match compiled {
                Some(Ok(built)) => {
                    notes.push(format!(
                        "`{}` was built for another system: loading it compiled from source",
                        path.display()
                    ));
                    format!("{command} '{}'", built.osdi_path.display())
                }
                Some(Err(why)) => {
                    notes.push(format!(
                        "`{}` was built for another system, and compiling its source failed: {why}",
                        path.display()
                    ));
                    line.to_owned()
                }
                None => line.to_owned(),
            }
        })
        .collect();
    (!notes.is_empty()).then(|| (lines.join("\n") + "\n", notes))
}
