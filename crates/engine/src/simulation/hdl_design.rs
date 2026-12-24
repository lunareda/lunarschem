// SPDX-License-Identifier: GPL-3.0-or-later
//! Which module uses which: the module at the top, what it needs, and what a Python test is for.

use std::collections::{BTreeMap, BTreeSet};

use ferroschem_hdl::{HdlModule, tested_module};

use super::hdl::{Sources, invalid};
use crate::EngineError;

/// The modules in the sources: which file each is in, and which modules it uses.
pub(super) struct Design {
    pub(super) modules: Vec<(String, HdlModule)>,
    uses: BTreeMap<String, BTreeSet<String>>,
    /// Sources without a module, such as packages.
    plain: BTreeSet<String>,
}

/// The only one of the modules `real`, which are not testbenches, that no other of them uses.
pub(super) fn only_top<'a>(
    real: &[&'a str],
    uses: &BTreeMap<String, BTreeSet<String>>,
) -> Result<&'a str, EngineError> {
    let used: BTreeSet<&String> = real
        .iter()
        .filter_map(|name| uses.get(*name))
        .flatten()
        .collect();
    let is_top = |name: &&&str| !used.iter().any(|used| used == *name);
    let tops: Vec<&str> = real.iter().filter(is_top).copied().collect();
    match tops.as_slice() {
        [top] => Ok(top),
        [] => Err(invalid("no module with ports to make a layout from")),
        tops => Err(invalid(format!(
            "which module becomes the layout? Give `top`: {}",
            tops.join(", ")
        ))),
    }
}

impl Design {
    pub(super) fn read(sources: &Sources, defines: &BTreeMap<String, String>) -> Self {
        let mut design = Self {
            modules: Vec::new(),
            uses: sources.uses(),
            plain: BTreeSet::new(),
        };
        for (path, read) in sources.modules(defines) {
            // A file that cannot be read is left to the tools, which say what is wrong.
            let modules = read.unwrap_or_default();
            if modules.is_empty() {
                design.plain.insert(path.clone());
            }
            let modules = modules.into_iter().map(|module| (path.clone(), module));
            design.modules.extend(modules);
        }
        design
    }

    pub(super) fn module(&self, name: &str) -> Option<&HdlModule> {
        let mut modules = self.modules.iter().map(|(_, module)| module);
        modules.find(|module| module.name == name)
    }

    /// The only module with ports that no other such module uses.
    pub(super) fn top(&self) -> Result<String, EngineError> {
        let modules = self.modules.iter().map(|(_, module)| module);
        let real = modules.filter(|module| !module.is_testbench_like);
        let real: Vec<&str> = real.map(|module| module.name.as_str()).collect();
        only_top(&real, &self.uses).map(str::to_owned)
    }

    /// The sources that `top` needs: a testbench, or a module it does not use, is left out.
    pub(super) fn needed(&self, top: &str) -> BTreeSet<String> {
        let mut needed = self.plain.clone();
        let mut seen = BTreeSet::new();
        let mut open = vec![top.to_owned()];
        while let Some(name) = open.pop() {
            let file = self.modules.iter().find(|(_, module)| module.name == name);
            needed.extend(file.map(|(path, _)| path.clone()));
            if seen.insert(name.clone()) {
                open.extend(self.uses.get(&name).into_iter().flatten().cloned());
            }
        }
        needed
    }

    /// The module that the Python test `path` is for: `counter` for `test_counter.py`, else the
    /// only module that no other uses.
    pub(super) fn tested_by(&self, path: &str) -> Result<String, EngineError> {
        match tested_module(path).filter(|of| self.module(of).is_some()) {
            Some(of) => Ok(of.to_owned()),
            None => self.top().map_err(|_| {
                invalid(format!(
                    "which module does {path} test? Name the file after it, such as test_counter.py for `counter`"
                ))
            }),
        }
    }
}
