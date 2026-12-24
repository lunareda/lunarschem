// SPDX-License-Identifier: GPL-3.0-or-later
//! Following a name through the sources of a project: where it is declared, and everywhere it has to
//! change when it is renamed.

use serde::{Deserialize, Serialize};

use crate::HdlError;
use crate::outline::{Outline, Symbol, SymbolKind, outline, word_at, words};
use crate::scan::{HdlSyntax, VERILOG_KEYWORDS, VHDL_KEYWORDS, VHDL_TYPES};

/// One source, by its path in the project.
#[derive(Debug, Clone, Copy)]
pub struct NamedSource<'a> {
    pub path: &'a str,
    pub text: &'a str,
}

/// Where a name is declared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub path: String,
    /// From 1.
    pub line: u32,
    /// Where the name starts, in bytes.
    pub start: usize,
    pub kind: SymbolKind,
}

/// One place where a renamed name stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameEdit {
    pub path: String,
    /// Where the old name starts, in bytes. Edits of one file are in order.
    pub start: usize,
}

struct Read<'a> {
    source: NamedSource<'a>,
    syntax: HdlSyntax,
    outline: Outline,
    /// The instances among the symbols, by where they start.
    instances: Vec<usize>,
}

impl Read<'_> {
    fn module_at(&self, at: usize) -> Option<&str> {
        self.scopes()
            .filter(|s| s.span.0 <= at && at <= s.span.1)
            .map(scope_name)
            .last()
    }

    fn scopes(&self) -> impl Iterator<Item = &Symbol> {
        self.outline
            .symbols
            .iter()
            .filter(|s| matches!(s.kind, SymbolKind::Module | SymbolKind::Architecture))
    }

    /// The instance whose connections `at` is in, when the word there follows a `.`, or in VHDL
    /// comes before `=>`.
    fn connection_at(&self, start: usize, length: usize) -> Option<&Symbol> {
        let text = self.source.text;
        let named = match self.syntax {
            HdlSyntax::Verilog => text.get(..start)?.trim_end().ends_with('.'),
            HdlSyntax::Vhdl => text
                .get(start.saturating_add(length)..)?
                .trim_start()
                .starts_with("=>"),
            HdlSyntax::Python | HdlSyntax::Spice | HdlSyntax::Text => false,
        };
        if !named {
            return None;
        }
        let symbols = &self.outline.symbols;
        let after = self
            .instances
            .partition_point(|&i| symbols.get(i).is_some_and(|s| s.span.0 <= start));
        let instance = symbols.get(*self.instances.get(after.checked_sub(1)?)?)?;
        (start < instance.span.1).then_some(instance)
    }
}

/// The module that what a scope holds belongs to: an architecture's entity.
fn scope_name(scope: &Symbol) -> &str {
    scope.of.as_deref().unwrap_or(&scope.name)
}

pub(crate) fn same(syntax: HdlSyntax, a: &str, b: &str) -> bool {
    match syntax {
        HdlSyntax::Vhdl => a.eq_ignore_ascii_case(b),
        _ => a == b,
    }
}

fn read<'a>(sources: &[NamedSource<'a>]) -> Vec<Read<'a>> {
    let read = |source: &NamedSource<'a>| {
        let syntax = HdlSyntax::for_path(source.path);
        let outline = outline(syntax, source.text);
        let symbols = outline.symbols.iter().enumerate();
        let instances = symbols.filter(|(_, s)| s.kind == SymbolKind::Instance);
        Read {
            source: *source,
            syntax,
            instances: instances.map(|(i, _)| i).collect(),
            outline,
        }
    };
    sources.iter().map(read).collect()
}

/// The declaration of `name` that is seen from the byte `start` of `here`, with its source.
fn declaration<'r, 'a>(
    all: &'r [Read<'a>],
    here: &'r Read<'a>,
    name: &str,
    start: usize,
) -> Option<(&'r Read<'a>, &'r Symbol)> {
    let is = |read: &Read<'_>, s: &Symbol| same(read.syntax, &s.name, name);
    let find = |wanted: &dyn Fn(&Symbol) -> bool| {
        // What is declared in the same file counts first.
        std::iter::once(here).chain(all).find_map(|read| {
            let mut symbols = read.outline.symbols.iter();
            symbols
                .find(|s| is(read, s) && wanted(s))
                .map(|s| (read, s))
        })
    };
    if let Some(module) = here
        .connection_at(start, name.len())
        .and_then(|instance| instance.of.as_deref())
    {
        return find(&|s| {
            same(here.syntax, &s.scope, module)
                && matches!(s.kind, SymbolKind::Port | SymbolKind::Parameter)
        });
    }
    let module = here.module_at(start);
    find(&|s| !s.scope.is_empty() && module.is_some_and(|m| same(here.syntax, &s.scope, m)))
        .or_else(|| find(&|s| s.kind == SymbolKind::Module))
        .or_else(|| {
            let mut symbols = here.outline.symbols.iter();
            symbols.find(|s| is(here, s)).map(|s| (here, s))
        })
}

/// Where the name at the byte `at` of the source `path` is declared.
#[must_use]
pub fn definition(sources: &[NamedSource<'_>], path: &str, at: usize) -> Option<Place> {
    let all = read(sources);
    let here = all.iter().find(|r| r.source.path == path)?;
    let word = word_at(here.source.text, at)?;
    let (read, symbol) = declaration(&all, here, word.text, word.start)?;
    Some(Place {
        path: read.source.path.to_owned(),
        line: symbol.line,
        start: symbol.start,
        kind: symbol.kind,
    })
}

/// The module that the name at the byte `at` of the source `path` belongs to, and the name.
#[must_use]
pub fn name_at(sources: &[NamedSource<'_>], path: &str, at: usize) -> Option<(String, String)> {
    let all = read(sources);
    let here = all.iter().find(|r| r.source.path == path)?;
    let word = word_at(here.source.text, at)?;
    let (_, symbol) = declaration(&all, here, word.text, word.start)?;
    let scope = Some(&symbol.scope).filter(|s| !s.is_empty())?;
    Some((scope.clone(), symbol.name.clone()))
}

/// Everywhere the name at the byte `at` of the source `path` has to become `new`.
///
/// A module changes in every source. A port or parameter changes in its module and where the module
/// is connected by name. Anything else changes in its module.
///
/// # Errors
/// There is no name there, or its declaration is not found; or `new` is no name, a word of the
/// language, or used already.
pub fn rename(
    sources: &[NamedSource<'_>],
    path: &str,
    at: usize,
    new: &str,
) -> Result<Vec<RenameEdit>, HdlError> {
    let invalid = |message: String| Err(HdlError::Invalid(message));
    let all = read(sources);
    let Some(here) = all.iter().find(|r| r.source.path == path) else {
        return invalid(format!("{path} is not among the sources"));
    };
    let Some(word) = word_at(here.source.text, at) else {
        return invalid("there is no name at the cursor".to_owned());
    };
    let old = word.text;
    let lower = new.to_ascii_lowercase();
    let reserved = match here.syntax {
        HdlSyntax::Verilog => VERILOG_KEYWORDS.contains(&new),
        HdlSyntax::Python | HdlSyntax::Spice | HdlSyntax::Text => {
            return invalid("not supported yet: renaming in this language".to_owned());
        }
        HdlSyntax::Vhdl => {
            VHDL_KEYWORDS.contains(&lower.as_str()) || VHDL_TYPES.contains(&lower.as_str())
        }
    };
    if reserved || word_at(new, new.len()).is_none_or(|w| w.text != new) {
        return invalid(format!("`{new}` cannot be a name"));
    }
    let Some((_, symbol)) = declaration(&all, here, old, word.start) else {
        return invalid(format!("the declaration of {old} is not in the sources"));
    };
    let is_module = symbol.kind == SymbolKind::Module;
    let connected = matches!(symbol.kind, SymbolKind::Port | SymbolKind::Parameter);
    let mut edits = Vec::new();
    for read in &all {
        for word in words(read.syntax, read.source.text) {
            let connection = read.connection_at(word.start, word.text.len());
            // Whether a word called this here would be the one that is renamed.
            let meant = match connection.and_then(|instance| instance.of.as_deref()) {
                Some(of) => connected && same(read.syntax, of, &symbol.scope),
                None => {
                    is_module
                        || read
                            .module_at(word.start)
                            .is_some_and(|module| same(read.syntax, module, &symbol.scope))
                }
            };
            if !meant {
                continue;
            }
            if same(read.syntax, word.text, new) && !same(read.syntax, old, new) {
                return invalid(format!("{new} is already used in {}", read.source.path));
            }
            if same(read.syntax, word.text, old) {
                edits.push(RenameEdit {
                    path: read.source.path.to_owned(),
                    start: word.start,
                });
            }
        }
    }
    Ok(edits)
}

#[cfg(test)]
mod tests {
    use super::*;

    const COUNTER: &str = "module counter #(parameter W = 4) (input clk, output reg [W-1:0] q);\n  always @(posedge clk) q <= q + 1;\nendmodule\n";
    const TOP: &str = "module top;\n  reg clk; // clk\n  wire [7:0] q;\n  counter #(.W(8)) u (.clk(clk), .q(q));\n  initial $display(\"clk\");\nendmodule\n";
    const SOURCES: [NamedSource<'_>; 2] = [
        NamedSource {
            path: "counter.v",
            text: COUNTER,
        },
        NamedSource {
            path: "top.v",
            text: TOP,
        },
    ];

    fn at(text: &str, part: &str, offset: usize) -> usize {
        text.find(part).map_or(usize::MAX, |i| i + offset)
    }

    /// The sources with the edits made.
    fn renamed(at: usize, new: &str, old: &str) -> Result<[String; 2], HdlError> {
        let edits = rename(&SOURCES, "top.v", at, new)?;
        Ok(SOURCES.map(|source| {
            let mut text = source.text.to_owned();
            for edit in edits.iter().rev().filter(|e| e.path == source.path) {
                text.replace_range(edit.start..edit.start + old.len(), new);
            }
            text
        }))
    }

    #[test]
    fn a_definition_is_found_through_a_named_connection_and_in_the_module() {
        let find = |offset| definition(&SOURCES, "top.v", offset);
        // `.clk(` is the counter's port, the `clk` in it the net of `top`.
        let port = find(at(TOP, ".clk(clk)", 2));
        assert_eq!(
            port.map(|p| (p.path, p.line)),
            Some(("counter.v".into(), 1))
        );
        let net = find(at(TOP, ".clk(clk)", 6));
        assert_eq!(net.map(|p| (p.path, p.line)), Some(("top.v".into(), 2)));
        let module = find(at(TOP, "counter", 3));
        assert_eq!(module.map(|p| p.kind), Some(SymbolKind::Module));
        assert_eq!(find(at(TOP, "always", 0)), None);
    }

    #[test]
    fn a_rename_changes_what_is_meant_and_nothing_else() -> Result<(), HdlError> {
        let [counter, top] = renamed(at(TOP, ".clk(clk)", 2), "clock", "clk")?;
        assert_eq!(counter, COUNTER.replace("clk", "clock"));
        assert_eq!(top, TOP.replace(".clk(", ".clock("));

        let [counter, top] = renamed(at(TOP, "reg clk", 5), "clock", "clk")?;
        assert_eq!(counter, COUNTER);
        let want = TOP
            .replace("reg clk", "reg clock")
            .replace("(clk)", "(clock)");
        assert_eq!(top, want);

        let [counter, top] = renamed(at(TOP, "counter", 0), "count", "counter")?;
        assert!(counter.starts_with("module count #") && top.contains("  count #(.W(8)) u"));

        for bad in ["q", "8x", "wire", "a b", ""] {
            assert!(renamed(at(TOP, "reg clk", 5), bad, "clk").is_err(), "{bad}");
        }
        Ok(())
    }
}
