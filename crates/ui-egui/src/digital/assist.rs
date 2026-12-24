// SPDX-License-Identifier: GPL-3.0-or-later
//! Help while typing in a source: the names to complete a word with, a module's connections, where
//! a name is declared, and renaming it everywhere.

use std::collections::BTreeMap;
use std::ops::Range;

use ferroschem_hdl::{
    HdlSyntax, PYTHON_KEYWORDS, SymbolKind, VERILOG_KEYWORDS, VHDL_KEYWORDS, VHDL_TYPES, WordSpan,
    outline, tested_module, word_at, words,
};
use serde_json::{Value, json};

use crate::app::FerroSchemUi;
use crate::digital::state::DigitalFile;
use crate::digital::typing;

/// Most names offered at once.
const MAX_OFFERED: usize = 40;

/// One way to complete the word at the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Offer {
    pub(crate) name: String,
    /// What it is, shown beside it.
    pub(crate) note: &'static str,
    /// What is put into the text, when that is more than the name.
    insert: Option<String>,
}

/// The names offered for the word at the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Completion {
    pub(crate) offers: Vec<Offer>,
    pub(crate) chosen: usize,
    /// The characters it replaces.
    range: Range<usize>,
    /// What is typed is a word of its own already, such as `end`: Enter then starts a new line
    /// unless another name was chosen with the arrows.
    whole: bool,
}

impl Completion {
    pub(crate) const fn takes_enter(&self) -> bool {
        !self.whole
    }

    pub(crate) fn step(&mut self, down: bool) {
        self.whole = false;
        let last = self.offers.len().saturating_sub(1);
        self.chosen = match (down, self.chosen) {
            (true, at) if at >= last => 0,
            (true, at) => at + 1,
            (false, 0) => last,
            (false, at) => at - 1,
        };
    }
}

/// The characters before the byte `at`.
pub(crate) fn char_index(text: &str, at: usize) -> usize {
    text.get(..at).map_or(0, |before| before.chars().count())
}

/// The byte of the character `index`.
pub(crate) fn byte_index(text: &str, index: usize) -> usize {
    let mut places = text.char_indices().map(|(at, _)| at);
    places.nth(index).unwrap_or(text.len())
}

/// The word around the character `index`.
pub(crate) fn word_around(text: &str, index: usize) -> Option<WordSpan<'_>> {
    word_at(text, byte_index(text, index))
}

/// Line and column of the character `index`, both from 1.
pub(crate) fn line_column(text: &str, index: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut column = 1usize;
    for c in text.chars().take(index) {
        if c == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

const fn note(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::Module => "module",
        SymbolKind::Architecture => "architecture",
        SymbolKind::Port => "port",
        SymbolKind::Parameter => "parameter",
        SymbolKind::Signal => "signal",
        SymbolKind::Function => "function",
        SymbolKind::Type => "type",
        SymbolKind::Instance => "instance",
    }
}

/// `counter u_counter (.clk(clk), ...);`, with the ports in lines of their own.
fn instance_text(syntax: HdlSyntax, module: &str, ports: &[String], space: &str) -> String {
    let (open, link, close) = match syntax {
        HdlSyntax::Verilog | HdlSyntax::Python => (format!("{module} u_{module} ("), "", ");"),
        HdlSyntax::Vhdl => (
            format!("u_{module} : entity work.{module} port map ("),
            " => ",
            ");",
        ),
    };
    let ports: Vec<String> = ports
        .iter()
        .map(|port| match syntax {
            HdlSyntax::Verilog | HdlSyntax::Python => format!("{space}  .{port}({port})"),
            HdlSyntax::Vhdl => format!("{space}  {port}{link}{port}"),
        })
        .collect();
    if ports.is_empty() {
        return format!("{open}{close}");
    }
    format!("{open}\n{}\n{space}{close}", ports.join(",\n"))
}

/// What the word that ends at the character `index` of `file` can become. `asked` offers names also
/// before the first letters are typed.
pub(crate) fn complete(
    files: &[DigitalFile],
    file: &DigitalFile,
    index: usize,
    asked: bool,
) -> Option<Completion> {
    let text = file.text.as_str();
    let syntax = HdlSyntax::for_path(&file.path);
    let end = byte_index(text, index);
    let word = word_at(text, end).filter(|w| w.start < end);
    let start = word.map_or(end, |w| w.start);
    let typed = text.get(start..end)?;
    if typed.len() < 2 && !asked {
        return None;
    }
    let before = text.get(..start)?;
    let line = before.rsplit('\n').next().unwrap_or_default();
    // Nothing is offered in a comment.
    let mark = comment_mark(syntax);
    if line.contains(mark) {
        return None;
    }
    let range = char_index(text, start)..index;
    let lower = typed.to_ascii_lowercase();
    let fits = |name: &str| name.to_ascii_lowercase().starts_with(&lower) && name != typed;
    let mut offers: BTreeMap<String, Offer> = BTreeMap::new();
    let mut offer = |name: &str, note: &'static str, insert: Option<String>| {
        if fits(name) || (insert.is_some() && name.to_ascii_lowercase().starts_with(&lower)) {
            offers
                .entry(format!("{name}{}", if insert.is_some() { "(" } else { "" }))
                .or_insert_with(|| Offer {
                    name: name.to_owned(),
                    note,
                    insert,
                });
        }
    };

    // After a `.` come the ports of the module that is connected.
    if syntax == HdlSyntax::Verilog && line.trim_end().ends_with('.') {
        let module = file
            .outline
            .symbols
            .iter()
            .filter(|s| s.kind == SymbolKind::Instance)
            .rfind(|s| s.span.0 <= start && start <= s.span.1)
            .and_then(|s| s.of.clone())?;
        for symbol in files.iter().flat_map(|f| &f.outline.symbols) {
            let connects = matches!(symbol.kind, SymbolKind::Port | SymbolKind::Parameter);
            if connects && symbol.scope == module {
                offer(&symbol.name, note(symbol.kind), None);
            }
        }
    } else if syntax == HdlSyntax::Python && line.trim_end().ends_with("dut.") {
        // The module under test: its ports and what is inside.
        let module = tested_module(&file.path)?;
        for symbol in files.iter().flat_map(|f| &f.outline.symbols) {
            if symbol.scope == module {
                offer(&symbol.name, note(symbol.kind), None);
            }
        }
    } else {
        for symbol in &file.outline.symbols {
            offer(&symbol.name, note(symbol.kind), None);
        }
        let space: String = line.chars().take_while(|c| c.is_whitespace()).collect();
        for symbol in files.iter().flat_map(|f| &f.outline.symbols) {
            if symbol.kind != SymbolKind::Module {
                continue;
            }
            offer(&symbol.name, "module", None);
            // At the start of a statement the whole instance can be put in.
            if line.trim().is_empty() && syntax != HdlSyntax::Python {
                let of_module = files.iter().flat_map(|f| &f.outline.symbols);
                let ports: Vec<String> = of_module
                    .filter(|s| s.kind == SymbolKind::Port && s.scope == symbol.name)
                    .map(|s| s.name.clone())
                    .collect();
                let instance = instance_text(syntax, &symbol.name, &ports, &space);
                offer(&symbol.name, "instance with its ports", Some(instance));
            }
        }
        let keywords: &[&[&str]] = match syntax {
            HdlSyntax::Verilog => &[VERILOG_KEYWORDS],
            HdlSyntax::Vhdl => &[VHDL_KEYWORDS, VHDL_TYPES],
            HdlSyntax::Python => &[PYTHON_KEYWORDS],
        };
        for keyword in keywords.iter().copied().flatten() {
            offer(keyword, "keyword", None);
        }
        // Names used here without a declaration that was read, such as a macro cell's.
        if !typed.is_empty() {
            for word in words(syntax, text) {
                offer(word.text, "", None);
            }
        }
    }
    let mut offers: Vec<Offer> = offers.into_values().collect();
    // What is declared goes before keywords and mere words.
    offers.sort_by_key(|o| match o.note {
        "" => 2,
        "keyword" => 1,
        _ => 0,
    });
    offers.truncate(MAX_OFFERED);
    let known = |name: &str| file.outline.symbols.iter().any(|s| s.name == name);
    let keyword = match syntax {
        HdlSyntax::Verilog => VERILOG_KEYWORDS.contains(&typed),
        HdlSyntax::Vhdl => VHDL_KEYWORDS.contains(&lower.as_str()),
        HdlSyntax::Python => PYTHON_KEYWORDS.contains(&typed),
    };
    let whole = typed.is_empty() || keyword || known(typed);
    (!offers.is_empty()).then_some(Completion {
        offers,
        chosen: 0,
        range,
        whole,
    })
}

/// What starts a comment that ends with its line.
pub(crate) const fn comment_mark(syntax: HdlSyntax) -> &'static str {
    match syntax {
        HdlSyntax::Verilog => "//",
        HdlSyntax::Vhdl => "--",
        HdlSyntax::Python => "#",
    }
}

/// The new name of a word, while it is typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RenameDraft {
    pub(crate) old: String,
    pub(crate) new: String,
    /// Line and column of the word, from 1.
    place: (usize, usize),
    /// Put the cursor into the field on the next frame.
    pub(crate) focus: bool,
    pub(crate) problem: Option<String>,
}

impl FerroSchemUi {
    /// Put the chosen name into the source `tab`. Returns where the cursor goes.
    pub(crate) fn accept_completion(&mut self, tab: u64) -> Option<usize> {
        let completion = self.digital.completion.take()?;
        let offer = completion.offers.get(completion.chosen)?;
        let new = offer.insert.as_deref().unwrap_or(&offer.name);
        let file = self.source_file_mut(tab)?;
        Some(typing::insert(&mut file.text, &completion.range, new))
    }

    pub(crate) fn name_params(&self, tab: u64, place: (usize, usize)) -> Option<Value> {
        let file = self.source_file(tab)?;
        Some(json!({
            "files": self.digital.files_param(),
            "path": file.path,
            "line": place.0,
            "column": place.1,
        }))
    }

    /// Show where the name at the character `index` of the source `tab` is declared.
    pub(crate) fn go_to_definition(&mut self, tab: u64, index: usize) {
        let Some(file) = self.source_file(tab) else {
            return;
        };
        let place = line_column(&file.text, index);
        let Some(params) = self.name_params(tab, place) else {
            return;
        };
        let found = self.session.execute("hdl.definition", &params);
        let found = found.unwrap_or_default();
        let (Some(path), Some(line)) = (found["path"].as_str(), found["line"].as_u64()) else {
            self.digital.editor_note = "The declaration is not in the sources".to_owned();
            return;
        };
        let line = u32::try_from(line).unwrap_or(u32::MAX);
        self.show_source_line(path, line);
    }

    /// Open the file that `module` is in, at its line.
    pub fn show_module(&mut self, module: &str) {
        let modules = &self.digital.modules;
        let Some(path) = modules
            .iter()
            .find(|m| m.name == module)
            .map(|m| m.path.clone())
        else {
            return;
        };
        let file = self.digital.files.iter().find(|file| file.path == path);
        let line = file.and_then(|file| {
            let named = outline(HdlSyntax::for_path(&path), &file.text).symbols;
            let mut named = named.into_iter();
            named.find(|s| s.kind == SymbolKind::Module && s.name == module)
        });
        self.show_source_line(&path, line.map_or(1, |symbol| symbol.line));
    }

    /// Lay the source `tab` out with Verible. It can be undone, and is not saved.
    pub(crate) fn format_source(&mut self, tab: u64) {
        let Some(file) = self.source_file(tab) else {
            return;
        };
        let params = json!({ "path": file.path, "text": file.text });
        let note = match self.session.execute("hdl.format", &params) {
            Ok(done) if done["changed"] == true => {
                if let (Some(file), Some(text)) = (self.source_file_mut(tab), done["text"].as_str())
                {
                    text.clone_into(&mut file.text);
                }
                "Formatted".to_owned()
            }
            Ok(_) => "It is formatted already".to_owned(),
            Err(e) => e.to_string(),
        };
        self.digital.editor_note = note;
        self.digital.refocus = true;
    }

    /// Ask for the new name of the word at the character `index`.
    pub(crate) fn begin_rename(&mut self, tab: u64, index: usize) {
        let Some(file) = self.source_file(tab) else {
            return;
        };
        let place = line_column(&file.text, index);
        let Some(word) = word_around(&file.text, index).map(|w| w.text.to_owned()) else {
            self.digital.editor_note = "Put the cursor on a name to rename it".to_owned();
            return;
        };
        self.digital.rename = Some(RenameDraft {
            new: word.clone(),
            old: word,
            place,
            focus: true,
            problem: None,
        });
    }

    /// Rename in every source. Each one that changes opens in a tab, unsaved, so that nothing is
    /// written before it was seen.
    pub(crate) fn finish_rename(&mut self, tab: u64) {
        let Some(draft) = self.digital.rename.clone() else {
            return;
        };
        let Some(mut params) = self.name_params(tab, draft.place) else {
            return;
        };
        params["name"] = json!(draft.new.trim());
        let renamed = match self.session.execute("hdl.rename", &params) {
            Ok(renamed) => renamed,
            Err(e) => {
                if let Some(draft) = &mut self.digital.rename {
                    draft.problem = Some(e.to_string());
                }
                return;
            }
        };
        self.digital.rename = None;
        let changed = renamed["files"].as_array().cloned().unwrap_or_default();
        for file in &changed {
            let (Some(path), Some(text)) = (file["path"].as_str(), file["text"].as_str()) else {
                continue;
            };
            let index = self.digital.files.iter().position(|f| f.path == path);
            let Some(index) = index else {
                continue;
            };
            // A file is only changed where it can be saved and undone: in a tab.
            self.open_source(index);
            let shown = self
                .front_source()
                .and_then(|tab| self.source_file_mut(tab));
            if let Some(file) = shown.filter(|f| f.path == path) {
                text.clone_into(&mut file.text);
            }
        }
        self.show_file_tab(tab);
        let count = renamed["changes"].as_u64().unwrap_or(0);
        let files = changed.len();
        let ending = if files == 1 { "" } else { "s" };
        self.digital.editor_note = format!(
            "{} is now {} in {count} places of {files} file{ending}. Save to keep it",
            draft.old,
            draft.new.trim()
        );
    }

    /// Close what is open over the source in front: the names offered, the new name, or find.
    /// Whether there was one.
    pub(crate) fn escape_source(&mut self) -> bool {
        if self.front_source().is_none() {
            return false;
        }
        let digital = &mut self.digital;
        let closed = digital.completion.take().is_some()
            || digital.rename.take().is_some()
            || std::mem::take(&mut digital.find_open);
        digital.refocus |= closed;
        closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::digital::state::DigitalUiState;

    fn state(top: &str) -> DigitalUiState {
        let mut state = DigitalUiState::default();
        let counter = "module counter(input clk, output reg [3:0] q);\nendmodule\n";
        let _ = state.add_file("counter.v", counter.to_owned(), None);
        let _ = state.add_file("top.v", top.to_owned(), None);
        state.refresh_outlines();
        state
    }

    fn offered(top: &str) -> Vec<String> {
        let state = state(top);
        let index = top.chars().count();
        let found = state
            .active_file()
            .and_then(|file| complete(&state.files, file, index, false));
        let offers = found.map(|c| c.offers).unwrap_or_default();
        offers.into_iter().map(|o| o.name).collect()
    }

    #[test]
    fn names_modules_and_the_ports_of_an_instance_are_offered() {
        assert_eq!(
            offered("module top;\n  wire count_en;\n  assign cou"),
            ["count_en", "counter"]
        );
        assert_eq!(offered("module top;\n  counter u (.cl"), ["clk"]);
        assert!(offered("module top; // cou").is_empty());
        assert!(
            offered("module top;\n  c").is_empty(),
            "one letter is too few"
        );
    }

    #[test]
    fn an_instance_is_put_in_with_its_ports() {
        let top = "module top;\n  counte";
        let mut state = state(top);
        let file = state.active_file().cloned();
        let found = file.and_then(|f| complete(&state.files, &f, top.chars().count(), false));
        let offers = found
            .as_ref()
            .map(|c| c.offers.as_slice())
            .unwrap_or_default();
        let instance = offers.iter().find_map(|o| o.insert.clone());
        assert_eq!(
            instance.as_deref(),
            Some("counter u_counter (\n    .clk(clk),\n    .q(q)\n  );")
        );
        state.files.clear();
    }
}
