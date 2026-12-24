// SPDX-License-Identifier: GPL-3.0-or-later
//! Names as a simulator or a layout has them, through the modules: `tb.dut.count[3]`.

use std::collections::BTreeSet;

use crate::names::{NamedSource, Place, same};
use crate::outline::{Symbol, SymbolKind, outline};
use crate::scan::HdlSyntax;

/// Most names given for one signal: a module can have very many instances.
const MAX_NAMES: usize = 1000;
/// Most modules one inside the other.
const MAX_DEPTH: usize = 64;

struct Declared<'a> {
    source: &'a str,
    syntax: HdlSyntax,
    symbol: Symbol,
}

/// The modules of the sources with what they declare.
pub struct Paths<'a> {
    declared: Vec<Declared<'a>>,
}

/// A part of a path without its bits: `count` of `count[3]`.
fn plain(part: &str) -> &str {
    part.split('[').next().unwrap_or(part)
}

impl<'a> Paths<'a> {
    #[must_use]
    pub fn new(sources: &[NamedSource<'a>]) -> Self {
        let mut declared = Vec::new();
        for source in sources {
            let syntax = HdlSyntax::for_path(source.path);
            for symbol in outline(syntax, source.text).symbols {
                declared.push(Declared {
                    source: source.path,
                    syntax,
                    symbol,
                });
            }
        }
        Self { declared }
    }

    fn module(&self, name: &str) -> Option<&str> {
        let mut modules = self.declared.iter();
        modules
            .find(|d| d.symbol.kind == SymbolKind::Module && same(d.syntax, &d.symbol.name, name))
            .map(|d| d.symbol.name.as_str())
    }

    fn inside<'s>(&'s self, module: &'s str) -> impl Iterator<Item = &'s Declared<'a>> {
        self.declared
            .iter()
            .filter(move |d| !d.symbol.scope.is_empty() && same(d.syntax, &d.symbol.scope, module))
    }

    /// Where what `path` names is declared. The path starts in the module `top`, or with the name of a
    /// module. Parts that are no instances, such as blocks and what a simulator puts around the design,
    /// are passed over.
    #[must_use]
    pub fn find(&self, top: Option<&str>, path: &str) -> Option<Place> {
        let mut parts: Vec<&str> = path.split(['.', '/']).map(plain).collect();
        parts.retain(|part| !part.is_empty());
        let name = parts.pop()?;
        let mut module = top.and_then(|top| self.module(top));
        for part in parts {
            let Some(here) = module else {
                module = self.module(part);
                continue;
            };
            let instance = self.inside(here).find(|d| {
                d.symbol.kind == SymbolKind::Instance && same(d.syntax, &d.symbol.name, part)
            });
            if let Some(of) = instance.and_then(|d| d.symbol.of.as_deref()) {
                module = Some(self.module(of)?);
            }
        }
        let found = match module {
            Some(module) => {
                let mut inside = self.inside(module);
                inside.find(|d| same(d.syntax, &d.symbol.name, name))
            }
            None => {
                let mut all = self.declared.iter();
                all.find(|d| {
                    d.symbol.kind == SymbolKind::Module && same(d.syntax, &d.symbol.name, name)
                })
            }
        }?;
        Some(Place {
            path: found.source.to_owned(),
            line: found.symbol.line,
            start: found.symbol.start,
            kind: found.symbol.kind,
        })
    }

    /// What `name` of `module` is called in `top`: once for each instance of the module there. The name of
    /// `top` itself is not part of it.
    #[must_use]
    pub fn names(&self, top: &str, module: &str, name: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut open = vec![(top.to_owned(), String::new(), Vec::<String>::new())];
        let mut looked_at = 0usize;
        while let Some((here, before, above)) = open.pop() {
            looked_at += 1;
            if out.len() >= MAX_NAMES || looked_at > MAX_NAMES * MAX_DEPTH {
                break;
            }
            if here == module {
                out.push(format!("{before}{name}"));
            }
            if above.len() >= MAX_DEPTH || above.contains(&here) {
                continue;
            }
            for instance in self.inside(&here) {
                let of = instance.symbol.of.as_deref();
                if instance.symbol.kind != SymbolKind::Instance {
                    continue;
                }
                if let Some(of) = of.and_then(|of| self.module(of)) {
                    let mut above = above.clone();
                    above.push(here.clone());
                    let inside = format!("{before}{}.", instance.symbol.name);
                    open.push((of.to_owned(), inside, above));
                }
            }
        }
        out.sort();
        out
    }

    /// The modules that no other uses.
    #[must_use]
    pub fn tops(&self) -> Vec<&str> {
        let instances = self
            .declared
            .iter()
            .filter(|d| d.symbol.kind == SymbolKind::Instance);
        let used: BTreeSet<&str> = instances
            .filter_map(|d| self.module(d.symbol.of.as_deref()?))
            .collect();
        let modules = self
            .declared
            .iter()
            .filter(|d| d.symbol.kind == SymbolKind::Module);
        modules
            .map(|d| d.symbol.name.as_str())
            .filter(|name| !used.contains(name))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOP: &str =
        "module top(input clk);\n  sub a(.clk(clk));\n  sub b(.clk(clk));\nendmodule\n";
    const SUB: &str = "module sub(input clk);\n  reg [3:0] state;\nendmodule\n";
    const TB: &str = "module tb;\n  reg clk;\n  top dut(.clk(clk));\nendmodule\n";

    #[test]
    fn a_path_leads_to_its_declaration_and_back() {
        let source = |path, text| NamedSource { path, text };
        let sources = [
            source("top.v", TOP),
            source("sub.v", SUB),
            source("tb.v", TB),
        ];
        let paths = Paths::new(&sources);
        let find = |top, path| {
            let place = paths.find(top, path)?;
            Some((place.path, place.line))
        };
        let state = Some(("sub.v".to_owned(), 2));
        // As a waveform has it, also inside of what a simulator adds, and as a layout of `top` has it.
        assert_eq!(find(None, "tb.dut.b.state[2]"), state);
        assert_eq!(find(None, "TOP.tb.dut.b.state"), state);
        assert_eq!(find(Some("top"), "a.state[0]"), state);
        assert_eq!(find(Some("top"), "clk"), Some(("top.v".to_owned(), 1)));
        assert_eq!(find(Some("top"), "_17_"), None);

        assert_eq!(paths.names("top", "sub", "state"), ["a.state", "b.state"]);
        assert_eq!(paths.names("tb", "top", "clk"), ["dut.clk"]);
        assert_eq!(paths.tops(), ["tb"]);
        // A module inside itself is no design, but must not hang.
        let own = [source("a.v", "module a;\n  a b();\nendmodule\n")];
        assert!(!Paths::new(&own).names("a", "a", "x").is_empty());
    }
}
