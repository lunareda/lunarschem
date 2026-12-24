// SPDX-License-Identifier: GPL-3.0-or-later
//! What a source declares and which modules it uses, for the editor: the outline, completion, Go to
//! Definition, Rename, and the tree of modules.
//!
//! It reads words, not grammar, so that it also works on text that does not compile yet. A name is
//! where a declaration would put it: `reg [7:0] a, b;` declares `a` and `b`.

use serde::{Deserialize, Serialize};

use crate::scan::{HdlSyntax, Token, tokens};

/// Most names kept of one file.
const MAX_SYMBOLS: usize = 50_000;

/// What a declared name is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolKind {
    /// A Verilog module, interface, package or program, or a VHDL entity or package.
    Module,
    /// A VHDL architecture.
    Architecture,
    Port,
    Parameter,
    Signal,
    Function,
    Type,
    /// A module placed in another.
    Instance,
}

/// A name a source declares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    /// The module it stands in; empty for a module itself.
    pub scope: String,
    /// The module an instance is made of, or the entity of an architecture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
    /// From 1.
    pub line: u32,
    /// Where the name starts, in bytes.
    pub start: usize,
    /// Where all of it starts and ends: a module up to its end, an instance with its connections,
    /// and for anything else its name.
    pub span: (usize, usize),
}

/// The names of one source, in the order they are declared.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outline {
    pub symbols: Vec<Symbol>,
}

/// A word of the source outside comments and strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordSpan<'a> {
    pub text: &'a str,
    pub start: usize,
}

/// A word or a mark such as `(`, with its line.
#[derive(Debug, Clone, Copy)]
struct Item<'a> {
    text: &'a str,
    start: usize,
    line: u32,
    keyword: bool,
}

impl Item<'_> {
    fn is_name(&self) -> bool {
        !self.keyword && self.text.starts_with(is_word_start)
    }
}

fn is_word_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$'
}

/// The words and marks of `text`, without comments, strings, numbers and spaces.
fn items(syntax: HdlSyntax, text: &str) -> Vec<Item<'_>> {
    let mut out = Vec::new();
    let mut line = 1u32;
    for (token, start, end) in tokens(syntax, text) {
        let stretch = text.get(start..end).unwrap_or_default();
        match token {
            Token::Comment | Token::String | Token::Number => {}
            Token::Keyword | Token::Builtin => out.push(Item {
                text: stretch,
                start,
                line,
                // A type of VHDL can be a name's type, but is never a name declared here.
                keyword: true,
            }),
            Token::Plain => {
                let mut line = line;
                let mut rest = stretch;
                let mut at = start;
                while let Some(c) = rest.chars().next() {
                    let size = if is_word_start(c) {
                        rest.find(|c| !is_word_char(c)).unwrap_or(rest.len())
                    } else {
                        c.len_utf8()
                    };
                    let (word, after) = rest.split_at(size);
                    if c == '\n' {
                        line = line.saturating_add(1);
                    } else if !c.is_whitespace() {
                        out.push(Item {
                            text: word,
                            start: at,
                            line,
                            keyword: false,
                        });
                    }
                    at = at.saturating_add(size);
                    rest = after;
                }
            }
        }
        let lines = stretch.bytes().filter(|b| *b == b'\n').count();
        line = line.saturating_add(u32::try_from(lines).unwrap_or(u32::MAX));
    }
    out
}

/// Every word of `text` that can be a name, in order.
#[must_use]
pub fn words(syntax: HdlSyntax, text: &str) -> Vec<WordSpan<'_>> {
    items(syntax, text)
        .into_iter()
        .filter(Item::is_name)
        .map(|item| WordSpan {
            text: item.text,
            start: item.start,
        })
        .collect()
}

/// The word that the byte `at` of `text` is in, or directly behind.
#[must_use]
pub fn word_at(text: &str, at: usize) -> Option<WordSpan<'_>> {
    let before = text.get(..at)?;
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word_char(*c))
        .last()
        .map_or(at, |(i, _)| i);
    let rest = text.get(start..)?;
    let size = rest.find(|c| !is_word_char(c)).unwrap_or(rest.len());
    let word = rest.get(..size)?;
    word.starts_with(is_word_start)
        .then_some(WordSpan { text: word, start })
}

/// What `text` declares.
#[must_use]
pub fn outline(syntax: HdlSyntax, text: &str) -> Outline {
    let items = items(syntax, text);
    let mut reader = Reader {
        items: &items,
        at: 0,
        scope: String::new(),
        out: Outline::default(),
    };
    match syntax {
        HdlSyntax::Verilog => reader.verilog(),
        HdlSyntax::Vhdl => reader.vhdl(),
        HdlSyntax::Python => reader.python(),
        HdlSyntax::Spice | HdlSyntax::Text => {}
    }
    reader.close_scope();
    reader.out
}

struct Reader<'a> {
    items: &'a [Item<'a>],
    at: usize,
    scope: String,
    out: Outline,
}

impl<'a> Reader<'a> {
    fn peek(&self, ahead: usize) -> Option<Item<'a>> {
        self.items.get(self.at.saturating_add(ahead)).copied()
    }

    /// The functions and classes.
    fn python(&mut self) {
        while let Some(item) = self.peek(0) {
            self.at = self.at.saturating_add(1);
            let kind = match item.text {
                "def" => SymbolKind::Function,
                "class" => SymbolKind::Type,
                _ => continue,
            };
            if let Some(name) = self.peek(0).filter(|name| item.keyword && name.is_name()) {
                let end = name.start.saturating_add(name.text.len());
                self.out.symbols.push(Symbol {
                    name: name.text.to_owned(),
                    kind,
                    scope: String::new(),
                    of: None,
                    line: name.line,
                    start: name.start,
                    span: (name.start, end),
                });
            }
        }
    }

    fn is(&self, ahead: usize, text: &str) -> bool {
        self.peek(ahead)
            .is_some_and(|item| item.text.eq_ignore_ascii_case(text))
    }

    /// Where the word or mark before this place ends.
    fn end(&self) -> usize {
        let last = self.at.checked_sub(1).and_then(|at| self.items.get(at));
        last.map_or(0, |item| item.start.saturating_add(item.text.len()))
    }

    /// The module read last ends here.
    fn close_scope(&mut self) {
        let end = self.end();
        let open = self.out.symbols.iter_mut().rev();
        let mut open =
            open.filter(|s| matches!(s.kind, SymbolKind::Module | SymbolKind::Architecture));
        if !self.scope.is_empty()
            && let Some(module) = open.next()
        {
            module.span.1 = end;
        }
        self.scope.clear();
    }

    fn add(&mut self, item: Item<'_>, kind: SymbolKind, of: Option<&str>) {
        if self.out.symbols.len() < MAX_SYMBOLS {
            self.out.symbols.push(Symbol {
                name: item.text.to_owned(),
                kind,
                scope: self.scope.clone(),
                of: of.map(str::to_owned),
                line: item.line,
                start: item.start,
                span: (item.start, item.start.saturating_add(item.text.len())),
            });
        }
    }

    /// The instance added last reaches from `start` to here.
    fn span_instance(&mut self, start: usize) {
        let end = self.end();
        if let Some(instance) = self.out.symbols.last_mut() {
            instance.span = (start, end);
        }
    }

    /// Past the bracket that closes the one here.
    fn skip_brackets(&mut self) {
        let mut depth = 0usize;
        while let Some(item) = self.peek(0) {
            self.at += 1;
            match item.text {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return;
                    }
                }
                _ if depth == 0 => return,
                _ => {}
            }
        }
    }

    /// To the end of the value given to a name: a `,` or `;`, or the `)` of a list around it.
    fn skip_value(&mut self) {
        while let Some(item) = self.peek(0) {
            match item.text {
                "," | ";" | ")" => return,
                "(" | "[" | "{" => self.skip_brackets(),
                _ => self.at += 1,
            }
        }
    }

    fn verilog(&mut self) {
        while let Some(item) = self.peek(0) {
            let keyword = if item.keyword { item.text } else { "" };
            match keyword {
                "module" | "macromodule" | "interface" | "package" | "program" => {
                    self.at += 1;
                    while self.is(0, "automatic") {
                        self.at += 1;
                    }
                    if let Some(name) = self.peek(0).filter(Item::is_name) {
                        self.at -= 1;
                        self.close_scope();
                        self.at += 1;
                        self.add(name, SymbolKind::Module, None);
                        name.text.clone_into(&mut self.scope);
                        self.at += 1;
                    }
                }
                "endmodule" | "endinterface" | "endpackage" | "endprogram" => {
                    self.at += 1;
                    self.close_scope();
                }
                "input" | "output" | "inout" => self.verilog_names(SymbolKind::Port),
                "parameter" | "localparam" => self.verilog_names(SymbolKind::Parameter),
                "wire" | "reg" | "logic" | "bit" | "integer" | "int" | "real" | "realtime"
                | "time" | "genvar" | "tri" | "supply0" | "supply1" => {
                    self.verilog_names(SymbolKind::Signal);
                }
                "function" | "task" => self.verilog_function(),
                "typedef" => self.verilog_typedef(),
                _ if item.is_name() && !self.scope.is_empty() => self.verilog_instance(item),
                _ => self.at += 1,
            }
        }
    }

    /// The names after `input`, `wire` or `parameter`, past the type and range between.
    fn verilog_names(&mut self, kind: SymbolKind) {
        self.at += 1;
        loop {
            // The type: words such as `wire signed`, a type's own name, and ranges.
            while let Some(item) = self.peek(0) {
                let typed = item.is_name() && self.peek(1).is_some_and(|next| next.is_name());
                if item.text == "[" {
                    self.skip_brackets();
                } else if typed || (item.keyword && is_verilog_type(item.text)) {
                    self.at += 1;
                } else {
                    break;
                }
            }
            let Some(name) = self.peek(0).filter(Item::is_name) else {
                return;
            };
            self.add(name, kind, None);
            self.at += 1;
            self.skip_value();
            if !self.is(0, ",") {
                return;
            }
            self.at += 1;
            // In a list of ports the next one can have a direction of its own.
            if self
                .peek(0)
                .is_some_and(|item| item.keyword && !is_verilog_type(item.text))
            {
                return;
            }
        }
    }

    /// `function automatic [7:0] name(` or `task name;`.
    fn verilog_function(&mut self) {
        self.at += 1;
        let mut last = None;
        while let Some(item) = self.peek(0) {
            match item.text {
                "(" | ";" => break,
                "[" => self.skip_brackets(),
                _ => {
                    if item.is_name() {
                        last = Some(item);
                    }
                    self.at += 1;
                }
            }
        }
        if let Some(name) = last {
            self.add(name, SymbolKind::Function, None);
        }
    }

    /// `typedef ... name;`
    fn verilog_typedef(&mut self) {
        let mut last = None;
        while let Some(item) = self.peek(0) {
            match item.text {
                ";" => break,
                "{" | "[" => self.skip_brackets(),
                _ => {
                    if item.is_name() {
                        last = Some(item);
                    }
                    self.at += 1;
                }
            }
        }
        if let Some(name) = last {
            self.add(name, SymbolKind::Type, None);
        }
    }

    /// `counter #(.WIDTH(4)) dut (` places a module; `state_t state;` declares a signal.
    /// Anything else is a statement, which declares nothing.
    fn verilog_instance(&mut self, module: Item<'a>) {
        let begins = self.at == 0
            || self
                .items
                .get(self.at - 1)
                .is_some_and(|before| matches!(before.text, ";" | ")" | "begin" | "end" | ":"))
            || self
                .items
                .get(self.at - 1)
                .is_some_and(|before| before.keyword && before.text.starts_with("end"))
            || self
                .items
                .get(self.at - 1)
                .is_some_and(|before| before.text == "generate");
        self.at += 1;
        if !begins {
            return;
        }
        let back = self.at;
        if self.is(0, "#") {
            self.at += 1;
            self.skip_brackets();
        }
        while self.is(0, "[") {
            self.skip_brackets();
        }
        let Some(name) = self.peek(0).filter(Item::is_name) else {
            self.at = back;
            return;
        };
        self.at += 1;
        while self.is(0, "[") {
            self.skip_brackets();
        }
        if self.is(0, "(") {
            self.add(name, SymbolKind::Instance, Some(module.text));
            self.skip_brackets();
            self.span_instance(module.start);
        } else if self.is(0, ";") || self.is(0, ",") || self.is(0, "=") {
            self.add(name, SymbolKind::Signal, None);
            self.skip_value();
            while self.is(0, ",") {
                self.at += 1;
                if let Some(name) = self.peek(0).filter(Item::is_name) {
                    self.add(name, SymbolKind::Signal, None);
                }
                self.skip_value();
            }
        } else {
            self.at = back;
        }
    }

    fn vhdl(&mut self) {
        while let Some(item) = self.peek(0) {
            let keyword = if item.keyword {
                item.text.to_ascii_lowercase()
            } else {
                String::new()
            };
            match keyword.as_str() {
                "end" => {
                    // `end entity counter;` closes, it declares nothing.
                    while self.peek(0).is_some() && !self.is(0, ";") {
                        self.at += 1;
                    }
                }
                "entity" | "package" if self.peek(1).is_some_and(|next| next.is_name()) => {
                    self.at += 1;
                    if let Some(name) = self.peek(0)
                        && self.is(1, "is")
                    {
                        self.close_scope();
                        self.add(name, SymbolKind::Module, None);
                        name.text.clone_into(&mut self.scope);
                    }
                    self.at += 1;
                }
                "architecture" => {
                    let (name, of) = (self.peek(1), self.peek(3));
                    if let (Some(name), Some(of)) = (name, of)
                        && self.is(2, "of")
                    {
                        self.close_scope();
                        self.add(name, SymbolKind::Architecture, Some(of.text));
                        of.text.clone_into(&mut self.scope);
                    }
                    self.at += 1;
                }
                "port" if self.is(1, "(") => {
                    self.at += 1;
                    self.vhdl_list(SymbolKind::Port);
                }
                "generic" if self.is(1, "(") => {
                    self.at += 1;
                    self.vhdl_list(SymbolKind::Parameter);
                }
                "signal" | "variable" => {
                    self.at += 1;
                    self.vhdl_names(SymbolKind::Signal);
                }
                "constant" => {
                    self.at += 1;
                    self.vhdl_names(SymbolKind::Parameter);
                }
                "function" | "procedure" | "type" | "subtype" => {
                    let kind = if keyword.ends_with("type") {
                        SymbolKind::Type
                    } else {
                        SymbolKind::Function
                    };
                    self.at += 1;
                    if let Some(name) = self.peek(0).filter(Item::is_name) {
                        self.add(name, kind, None);
                    }
                }
                _ if item.is_name() && self.is(1, ":") && !self.is(2, "=") => {
                    self.vhdl_instance(item);
                }
                _ => self.at += 1,
            }
        }
    }

    /// `(clk, rst : in std_logic; q : out std_logic)` after `port` or `generic`.
    fn vhdl_list(&mut self, kind: SymbolKind) {
        self.at += 1;
        while let Some(item) = self.peek(0) {
            match item.text {
                ")" => {
                    self.at += 1;
                    return;
                }
                ";" => self.at += 1,
                _ if item.text.eq_ignore_ascii_case("signal")
                    || item.text.eq_ignore_ascii_case("constant") =>
                {
                    self.at += 1;
                }
                _ if item.is_name() => {
                    self.vhdl_names(kind);
                    while let Some(item) = self.peek(0) {
                        match item.text {
                            ";" | ")" => break,
                            "(" => self.skip_brackets(),
                            _ => self.at += 1,
                        }
                    }
                }
                _ => return,
            }
        }
    }

    /// `a, b : type`, up to the colon.
    fn vhdl_names(&mut self, kind: SymbolKind) {
        while let Some(name) = self.peek(0).filter(Item::is_name) {
            self.add(name, kind, None);
            self.at += 1;
            if !self.is(0, ",") {
                return;
            }
            self.at += 1;
        }
    }

    /// `dut : entity work.counter port map (` or `dut : counter port map (`.
    fn vhdl_instance(&mut self, label: Item<'a>) {
        self.at += 2;
        let mut module = None;
        while let Some(item) = self.peek(0) {
            let word = item.text.to_ascii_lowercase();
            match word.as_str() {
                "entity" | "component" | "work" | "." => {}
                "port" | "generic" if self.is(1, "map") => {
                    if let Some(module) = module {
                        self.add(label, SymbolKind::Instance, Some(module));
                        while self.peek(0).is_some() && !self.is(0, ";") {
                            self.at += 1;
                        }
                        self.span_instance(label.start);
                    }
                    return;
                }
                _ if item.is_name() => module = Some(item.text),
                _ => return,
            }
            self.at += 1;
        }
    }
}

fn is_verilog_type(word: &str) -> bool {
    matches!(
        word,
        "wire"
            | "reg"
            | "logic"
            | "bit"
            | "signed"
            | "unsigned"
            | "integer"
            | "int"
            | "real"
            | "realtime"
            | "time"
            | "tri"
            | "supply0"
            | "supply1"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(outline: &Outline, kind: SymbolKind) -> Vec<&str> {
        let of_kind = outline.symbols.iter().filter(|s| s.kind == kind);
        of_kind.map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn verilog_declarations_and_instances_are_found_in_text_that_does_not_compile() {
        let text = "// module no;\nmodule top #(parameter W = 8, D = f(2, 3)) (\n  input wire clk, rst_n,\n  output reg [W-1:0] q, output done\n);\n  localparam N = 4;\n  wire [3:0] a, b = c;\n  state_t state;\n  counter #(.WIDTH(W)) u_count (.clk(clk), .q(a));\n  counter u_two (.clk(clk));\n  function automatic [7:0] next(input [7:0] x);\n    next = x;\n  endfunction\n  always @(posedge clk) begin\n    q <= a;\n    if (rst_n) q = b;\n  end\nendmodule\nmodule half(";
        let got = outline(HdlSyntax::Verilog, text);
        assert_eq!(names(&got, SymbolKind::Module), ["top", "half"]);
        assert_eq!(
            names(&got, SymbolKind::Port),
            ["clk", "rst_n", "q", "done", "x"]
        );
        assert_eq!(names(&got, SymbolKind::Parameter), ["W", "D", "N"]);
        assert_eq!(names(&got, SymbolKind::Signal), ["a", "b", "state"]);
        assert_eq!(names(&got, SymbolKind::Function), ["next"]);
        assert_eq!(names(&got, SymbolKind::Instance), ["u_count", "u_two"]);
        let count = got.symbols.iter().find(|s| s.name == "u_count");
        assert_eq!(count.and_then(|s| s.of.as_deref()), Some("counter"));
        assert_eq!(count.map(|s| (s.line, s.scope.as_str())), Some((9, "top")));
    }

    #[test]
    fn vhdl_declarations_and_instances_are_found() {
        let text = "library ieee;\nentity Counter is\n  generic (WIDTH : integer := 8);\n  port (clk, rst : in std_logic; q : out std_logic_vector(WIDTH-1 downto 0));\nend entity Counter;\narchitecture rtl of Counter is\n  signal n, m : unsigned(7 downto 0);\n  type state_t is (idle, busy);\nbegin\n  u1 : entity work.adder port map (a => n);\n  p : process (clk) begin\n    n <= m;\n  end process;\nend rtl;\n";
        let got = outline(HdlSyntax::Vhdl, text);
        assert_eq!(names(&got, SymbolKind::Module), ["Counter"]);
        assert_eq!(names(&got, SymbolKind::Architecture), ["rtl"]);
        assert_eq!(names(&got, SymbolKind::Port), ["clk", "rst", "q"]);
        assert_eq!(names(&got, SymbolKind::Parameter), ["WIDTH"]);
        assert_eq!(names(&got, SymbolKind::Signal), ["n", "m"]);
        assert_eq!(names(&got, SymbolKind::Type), ["state_t"]);
        let instance = got.symbols.iter().find(|s| s.kind == SymbolKind::Instance);
        assert_eq!(instance.and_then(|s| s.of.as_deref()), Some("adder"));
    }

    #[test]
    fn a_word_is_found_from_inside_and_from_its_end() {
        let text = "assign qµ = clk_2;";
        let at = text.find("clk_2").unwrap_or_default();
        for offset in [0, 3, 5] {
            let word = word_at(text, at + offset);
            assert_eq!(word.map(|w| (w.text, w.start)), Some(("clk_2", at)));
        }
        assert_eq!(word_at(text, text.len()), None);
        assert_eq!(word_at("a 12", 4), None);
    }
}
