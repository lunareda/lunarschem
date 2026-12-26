// SPDX-License-Identifier: GPL-3.0-or-later
//! The compiled Verilog-A libraries a run loads: those compiled in this session, and those the
//! design's symbols name.

use std::path::Path;

use lunarschem_core::Symbol;
use lunarschem_sim::{OpenVafConfig, SimError};

use crate::{EngineError, Session};

impl Session {
    /// The libraries `deck` needs. A compiled library is a program, and a design may come from
    /// anyone, so of those that symbols name only the ones this computer compiled are loaded.
    pub(crate) fn osdi_libs_of_deck(&self, deck: &str) -> Result<Vec<String>, EngineError> {
        let mut libs = self.script_runtime.config.sim.osdi_libs.clone();
        let cache = OpenVafConfig::default().cache_dir;
        let mut missing = None;
        let symbols = self
            .library
            .symbols()
            .chain(self.external_symbols.symbols());
        for (name, symbol) in symbols {
            let (Some(lib), Some(module)) = (prop(symbol, "osdi_lib"), prop(symbol, "osdi_module"))
            else {
                continue;
            };
            if libs.iter().any(|l| holds(l, module)) || !has_model_of(deck, module) {
                continue;
            }
            if !is_in(Path::new(lib), &cache) {
                missing = missing.or(Some((name, module)));
                continue;
            }
            libs.push(lib.to_owned());
        }
        match missing.filter(|(_, module)| !libs.iter().any(|l| holds(l, module))) {
            None => Ok(libs),
            Some((name, module)) => Err(SimError::InvalidConfig(format!(
                "the Verilog-A model `{module}` of the symbol `{name}` is not compiled on this \
                 computer. Compile its .va file again, then use the new symbol"
            ))
            .into()),
        }
    }
}

/// Whether the library file `lib` was compiled from `module`: its name is `<module>_<key>.osdi`.
pub(crate) fn holds(lib: &str, module: &str) -> bool {
    Path::new(lib)
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.rsplit_once('_'))
        .is_some_and(|(name, _)| name == module)
}

fn prop<'a>(symbol: &'a Symbol, key: &str) -> Option<&'a str> {
    let value = symbol.props.get(key)?.trim();
    (!value.is_empty()).then_some(value)
}

/// Whether `deck` has a `.model` of the type `module`.
fn has_model_of(deck: &str, module: &str) -> bool {
    deck.lines().any(|line| {
        let mut words = line.split_ascii_whitespace();
        words
            .next()
            .is_some_and(|w| w.eq_ignore_ascii_case(".model"))
            && words.nth(1).is_some_and(|kind| {
                kind.split('(')
                    .next()
                    .is_some_and(|k| k.eq_ignore_ascii_case(module))
            })
    })
}

fn is_in(file: &Path, dir: &Path) -> bool {
    match (
        lunarschem_files::real_path(file),
        lunarschem_files::real_path(dir),
    ) {
        (Ok(file), Ok(dir)) => file.is_file() && file.starts_with(dir),
        _ => false,
    }
}
