// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust Tcl dodekalogue lexer and AST parser.
//!
//! Implements Tcl's core word-splitting and substitution rules (`{...}` no-subst braces,
//! `"..."` quoted substitutions, `[...]` command substitutions, `$var` / `$arr(idx)` /
//! `$::ns::var`, `#` comments, `;` / newline separators, and backslash continuations)
//! with explicit byte, command, and nesting caps.

use crate::{ScriptError, ScriptLimits};

/// A parsed Tcl script consisting of zero or more commands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Script {
    pub commands: Vec<Command>,
}

/// A single Tcl command (word list) along with its 1-based starting line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub words: Vec<Word>,
    pub line: usize,
}

/// A parsed Tcl word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Word {
    /// A `{...}` braced word preserved literally (except `\\\n` folding).
    Braced(String),
    /// A bare or `"..."` word composed of literal spans, variable refs, and command substitutions.
    Parts(Vec<WordPart>),
    /// Tcl 8.5+ `{*}word` list-expansion prefix.
    Expand(Box<Word>),
}

/// One substitution segment inside an unbraced [`Word`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WordPart {
    Literal(String),
    Var(VarRef),
    CommandSub(Script),
}

/// A `$name` or `$name(index)` variable reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarRef {
    pub name: String,
    pub index: Option<Vec<WordPart>>,
}

/// Parse `input` as a Tcl [`Script`] using [`ScriptLimits::default()`].
pub fn parse_script(input: &str) -> Result<Script, ScriptError> {
    parse_script_with_limits(input, &ScriptLimits::default())
}

/// Parse `input` as a Tcl [`Script`] enforcing `limits`.
pub fn parse_script_with_limits(input: &str, limits: &ScriptLimits) -> Result<Script, ScriptError> {
    if input.len() > limits.max_script_bytes {
        return Err(ScriptError::InputTooLarge {
            size: input.len(),
            max: limits.max_script_bytes,
        });
    }

    // Normalize CRLF -> LF up front so line counting and continuations are uniform.
    let normalized = if input.contains('\r') {
        input.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        input.to_owned()
    };

    let mut parser = Parser {
        src: &normalized,
        pos: 0,
        line: 1,
        limits,
        total_commands: 0,
    };
    parser.parse_block(false, 0)
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
    line: usize,
    limits: &'a ScriptLimits,
    total_commands: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        self.src.get(self.pos..).unwrap_or("")
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn starts_with(&self, pat: &str) -> bool {
        self.rest().starts_with(pat)
    }

    fn next_char(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
        }
        Some(ch)
    }

    fn syntax(&self, line: usize, msg: impl Into<String>) -> ScriptError {
        ScriptError::Syntax {
            line,
            message: msg.into(),
        }
    }

    /// Skip horizontal spaces/tabs and `\\\n[ \t]*` line continuations.
    fn skip_hspace_and_continuations(&mut self) {
        loop {
            match self.peek() {
                Some(' ' | '\t') => {
                    self.next_char();
                }
                Some('\\') if self.starts_with("\\\n") => {
                    self.next_char();
                    self.next_char();
                    while matches!(self.peek(), Some(' ' | '\t')) {
                        self.next_char();
                    }
                }
                _ => break,
            }
        }
    }

    /// Skip whitespace and `;` / `\n` separators between commands.
    fn skip_command_separators(&mut self) {
        loop {
            self.skip_hspace_and_continuations();
            if matches!(self.peek(), Some(';' | '\n')) {
                self.next_char();
            } else {
                break;
            }
        }
    }

    /// Skip a `#` comment line (honoring trailing `\` line continuations).
    fn skip_comment(&mut self) {
        while let Some(ch) = self.next_char() {
            if ch == '\\' && self.peek() == Some('\n') {
                self.next_char();
                continue;
            }
            if ch == '\n' {
                break;
            }
        }
    }

    fn parse_block(&mut self, stop_on_bracket: bool, depth: usize) -> Result<Script, ScriptError> {
        if depth > self.limits.max_nesting_depth {
            return Err(ScriptError::LimitExceeded(
                "Tcl command nesting exceeds max_nesting_depth",
            ));
        }

        let mut commands = Vec::new();
        loop {
            self.skip_command_separators();
            match self.peek() {
                None => {
                    if stop_on_bracket {
                        return Err(self.syntax(self.line, "unclosed '[' command substitution"));
                    }
                    break;
                }
                Some(']') if stop_on_bracket => {
                    self.next_char();
                    break;
                }
                Some('#') => {
                    self.skip_comment();
                }
                Some(_) => {
                    let cmd_line = self.line;
                    let mut words = Vec::new();
                    loop {
                        self.skip_hspace_and_continuations();
                        match self.peek() {
                            None | Some(';' | '\n') => break,
                            Some(']') if stop_on_bracket => break,
                            Some('{') => {
                                let text = self.read_braced_word()?;
                                if text == "*" && !self.at_word_boundary(stop_on_bracket) {
                                    let inner = match self.peek() {
                                        Some('{') => {
                                            let s = self.read_braced_word()?;
                                            self.ensure_word_boundary(
                                                stop_on_bracket,
                                                "close-brace",
                                            )?;
                                            Word::Braced(s)
                                        }
                                        Some('"') => {
                                            let p = self.read_quoted_word(depth)?;
                                            self.ensure_word_boundary(
                                                stop_on_bracket,
                                                "close-quote",
                                            )?;
                                            Word::Parts(p)
                                        }
                                        _ => Word::Parts(
                                            self.read_bare_word(stop_on_bracket, depth)?,
                                        ),
                                    };
                                    words.push(Word::Expand(Box::new(inner)));
                                } else {
                                    self.ensure_word_boundary(stop_on_bracket, "close-brace")?;
                                    words.push(Word::Braced(text));
                                }
                            }
                            Some('"') => {
                                let parts = self.read_quoted_word(depth)?;
                                self.ensure_word_boundary(stop_on_bracket, "close-quote")?;
                                words.push(Word::Parts(parts));
                            }
                            Some(_) => {
                                let parts = self.read_bare_word(stop_on_bracket, depth)?;
                                words.push(Word::Parts(parts));
                            }
                        }
                    }
                    if !words.is_empty() {
                        self.total_commands += 1;
                        if self.total_commands > self.limits.max_commands {
                            return Err(ScriptError::LimitExceeded(
                                "script command count exceeds max_commands",
                            ));
                        }
                        commands.push(Command {
                            words,
                            line: cmd_line,
                        });
                    }
                }
            }
        }
        Ok(Script { commands })
    }

    fn at_word_boundary(&self, stop_on_bracket: bool) -> bool {
        match self.peek() {
            None | Some(' ' | '\t' | '\n' | ';') => true,
            Some(']') if stop_on_bracket => true,
            Some('\\') if self.starts_with("\\\n") => true,
            Some(_) => false,
        }
    }

    fn ensure_word_boundary(&self, stop_on_bracket: bool, kind: &str) -> Result<(), ScriptError> {
        if self.at_word_boundary(stop_on_bracket) {
            Ok(())
        } else {
            Err(self.syntax(self.line, format!("extra characters after {kind}")))
        }
    }

    fn read_braced_word(&mut self) -> Result<String, ScriptError> {
        let start_line = self.line;
        self.next_char(); // consume '{'
        let mut out = String::new();
        let mut brace_depth = 1usize;

        while let Some(ch) = self.next_char() {
            match ch {
                '\\' => {
                    if self.peek() == Some('\n') {
                        self.next_char();
                        while matches!(self.peek(), Some(' ' | '\t')) {
                            self.next_char();
                        }
                        out.push(' ');
                    } else if let Some(escaped) = self.next_char() {
                        out.push('\\');
                        out.push(escaped);
                    } else {
                        out.push('\\');
                    }
                }
                '{' => {
                    brace_depth += 1;
                    if brace_depth > self.limits.max_nesting_depth {
                        return Err(ScriptError::LimitExceeded(
                            "brace nesting exceeds max_nesting_depth",
                        ));
                    }
                    out.push('{');
                }
                '}' => {
                    brace_depth -= 1;
                    if brace_depth == 0 {
                        return Ok(out);
                    }
                    out.push('}');
                }
                other => out.push(other),
            }
        }

        Err(self.syntax(start_line, "unclosed '{' braced word"))
    }

    fn read_quoted_word(&mut self, depth: usize) -> Result<Vec<WordPart>, ScriptError> {
        let start_line = self.line;
        self.next_char(); // consume '"'
        let mut parts = Vec::new();
        let mut lit = String::new();

        while let Some(ch) = self.peek() {
            match ch {
                '"' => {
                    self.next_char();
                    flush_literal(&mut lit, &mut parts);
                    return Ok(parts);
                }
                '\\' => {
                    self.next_char();
                    self.push_backslash_escape(&mut lit);
                }
                '$' => {
                    self.next_char();
                    if let Some(var_ref) = self.read_var_ref(depth)? {
                        flush_literal(&mut lit, &mut parts);
                        parts.push(WordPart::Var(var_ref));
                    } else {
                        lit.push('$');
                    }
                }
                '[' => {
                    self.next_char();
                    flush_literal(&mut lit, &mut parts);
                    let sub = self.parse_block(true, depth + 1)?;
                    parts.push(WordPart::CommandSub(sub));
                }
                _ => {
                    self.next_char();
                    lit.push(ch);
                }
            }
        }

        Err(self.syntax(start_line, "unclosed '\"' quoted word"))
    }

    fn read_bare_word(
        &mut self,
        stop_on_bracket: bool,
        depth: usize,
    ) -> Result<Vec<WordPart>, ScriptError> {
        let mut parts = Vec::new();
        let mut lit = String::new();

        while let Some(ch) = self.peek() {
            match ch {
                ' ' | '\t' | '\n' | ';' => break,
                ']' if stop_on_bracket => break,
                '\\' if self.starts_with("\\\n") => break,
                '\\' => {
                    self.next_char();
                    self.push_backslash_escape(&mut lit);
                }
                '$' => {
                    self.next_char();
                    if let Some(var_ref) = self.read_var_ref(depth)? {
                        flush_literal(&mut lit, &mut parts);
                        parts.push(WordPart::Var(var_ref));
                    } else {
                        lit.push('$');
                    }
                }
                '[' => {
                    self.next_char();
                    flush_literal(&mut lit, &mut parts);
                    let sub = self.parse_block(true, depth + 1)?;
                    parts.push(WordPart::CommandSub(sub));
                }
                _ => {
                    self.next_char();
                    lit.push(ch);
                }
            }
        }

        flush_literal(&mut lit, &mut parts);
        Ok(parts)
    }

    fn read_var_ref(&mut self, depth: usize) -> Result<Option<VarRef>, ScriptError> {
        if self.peek() == Some('{') {
            let start_line = self.line;
            self.next_char(); // '{'
            let mut name = String::new();
            while let Some(ch) = self.next_char() {
                if ch == '}' {
                    return Ok(Some(VarRef { name, index: None }));
                }
                name.push(ch);
            }
            return Err(self.syntax(start_line, "unclosed '${...}' variable reference"));
        }

        let mut name = String::new();
        loop {
            if self.starts_with("::") {
                self.next_char();
                self.next_char();
                name.push_str("::");
                continue;
            }
            match self.peek() {
                Some(ch) if ch.is_ascii_alphanumeric() || ch == '_' => {
                    self.next_char();
                    name.push(ch);
                }
                _ => break,
            }
        }

        if name.is_empty() {
            return Ok(None);
        }

        let index = if self.peek() == Some('(') {
            Some(self.read_array_index(depth)?)
        } else {
            None
        };

        Ok(Some(VarRef { name, index }))
    }

    fn read_array_index(&mut self, depth: usize) -> Result<Vec<WordPart>, ScriptError> {
        if depth + 1 > self.limits.max_nesting_depth {
            return Err(ScriptError::LimitExceeded(
                "array index nesting exceeds max_nesting_depth",
            ));
        }
        let start_line = self.line;
        self.next_char(); // consume '('
        let mut parts = Vec::new();
        let mut lit = String::new();
        let mut paren_depth = 1usize;

        while let Some(ch) = self.peek() {
            match ch {
                ')' => {
                    self.next_char();
                    paren_depth -= 1;
                    if paren_depth == 0 {
                        flush_literal(&mut lit, &mut parts);
                        return Ok(parts);
                    }
                    lit.push(')');
                }
                '(' => {
                    self.next_char();
                    paren_depth += 1;
                    lit.push('(');
                }
                '\\' => {
                    self.next_char();
                    self.push_backslash_escape(&mut lit);
                }
                '$' => {
                    self.next_char();
                    if let Some(var_ref) = self.read_var_ref(depth + 1)? {
                        flush_literal(&mut lit, &mut parts);
                        parts.push(WordPart::Var(var_ref));
                    } else {
                        lit.push('$');
                    }
                }
                '[' => {
                    self.next_char();
                    flush_literal(&mut lit, &mut parts);
                    let sub = self.parse_block(true, depth + 1)?;
                    parts.push(WordPart::CommandSub(sub));
                }
                _ => {
                    self.next_char();
                    lit.push(ch);
                }
            }
        }

        Err(self.syntax(start_line, "unclosed array index '('"))
    }

    fn push_backslash_escape(&mut self, out: &mut String) {
        let Some(next) = self.next_char() else {
            out.push('\\');
            return;
        };
        match next {
            'a' => out.push('\x07'),
            'b' => out.push('\x08'),
            'f' => out.push('\x0c'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'v' => out.push('\x0b'),
            '\n' => {
                while matches!(self.peek(), Some(' ' | '\t')) {
                    self.next_char();
                }
                out.push(' ');
            }
            'x' => {
                if let Some(ch) = self.read_hex_escape(2) {
                    out.push(ch);
                } else {
                    out.push('x');
                }
            }
            'u' => {
                if let Some(ch) = self.read_hex_escape(4) {
                    out.push(ch);
                } else {
                    out.push('u');
                }
            }
            other => out.push(other),
        }
    }

    fn read_hex_escape(&mut self, max_digits: usize) -> Option<char> {
        let mut digits = String::new();
        for _ in 0..max_digits {
            match self.peek() {
                Some(ch) if ch.is_ascii_hexdigit() => {
                    self.next_char();
                    digits.push(ch);
                }
                _ => break,
            }
        }
        if digits.is_empty() {
            return None;
        }
        let code = u32::from_str_radix(&digits, 16).ok()?;
        char::from_u32(code)
    }
}

fn flush_literal(lit: &mut String, parts: &mut Vec<WordPart>) {
    if lit.is_empty() {
        return;
    }
    let taken = std::mem::take(lit);
    if let Some(WordPart::Literal(prev)) = parts.last_mut() {
        prev.push_str(&taken);
    } else {
        parts.push(WordPart::Literal(taken));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xschemrc_commands_comments_and_nested_substitutions() {
        let src = r#"
# Comment line \
continued comment
set XSCHEM_LIBRARY_PATH {}
append XSCHEM_LIBRARY_PATH :${XSCHEM_SHAREDIR}/xschem_library/devices
append XSCHEM_LIBRARY_PATH :[file dirname [file normalize [info script]]]
set dircolor(sky130_fd_pr$) blue
if { [info exists ::env(XSCHEM_USER_LIBRARY_PATH)] } {
    append XSCHEM_LIBRARY_PATH :$env(XSCHEM_USER_LIBRARY_PATH)
}
"#;
        let Ok(script) = parse_script(src) else {
            assert!(parse_script(src).is_ok());
            return;
        };
        assert_eq!(script.commands.len(), 5);
        assert_eq!(
            script.commands[0].words,
            vec![
                Word::Parts(vec![WordPart::Literal("set".into())]),
                Word::Parts(vec![WordPart::Literal("XSCHEM_LIBRARY_PATH".into())]),
                Word::Braced(String::new()),
            ]
        );
        assert_eq!(
            script.commands[1].words[2],
            Word::Parts(vec![
                WordPart::Literal(":".into()),
                WordPart::Var(VarRef {
                    name: "XSCHEM_SHAREDIR".into(),
                    index: None
                }),
                WordPart::Literal("/xschem_library/devices".into()),
            ])
        );
        assert!(matches!(
            &script.commands[2].words[2],
            Word::Parts(parts) if parts.first() == Some(&WordPart::Literal(":".into()))
                && matches!(parts.get(1), Some(WordPart::CommandSub(_)))
        ));
    }

    #[test]
    fn parses_sky130_tcleval_and_escaped_brackets() {
        let src = r#"R=[to_eng [ev { 0.125 * @L / @W / @mult }]]; append txt "gm=[to_eng $devpath\[gm\]]\n""#;
        let Ok(script) = parse_script(src) else {
            assert!(parse_script(src).is_ok());
            return;
        };
        assert_eq!(script.commands.len(), 2);
        assert_eq!(script.commands[0].words.len(), 1);
        assert!(matches!(
            &script.commands[1].words[2],
            Word::Parts(parts) if parts.first() == Some(&WordPart::Literal("gm=".into()))
                && matches!(parts.get(1), Some(WordPart::CommandSub(_)))
                && parts.get(2) == Some(&WordPart::Literal("\n".into()))
        ));
    }

    #[test]
    fn parses_array_var_with_dynamic_index_and_line_continuations() {
        let src = "set x $arr($k) \\\n  [expr {$a + 1}]";
        let Ok(script) = parse_script(src) else {
            assert!(parse_script(src).is_ok());
            return;
        };
        assert_eq!(script.commands.len(), 1);
        assert_eq!(script.commands[0].words.len(), 4);
        assert_eq!(
            script.commands[0].words[2],
            Word::Parts(vec![WordPart::Var(VarRef {
                name: "arr".into(),
                index: Some(vec![WordPart::Var(VarRef {
                    name: "k".into(),
                    index: None,
                })]),
            })])
        );
    }

    #[test]
    fn rejects_unclosed_delimiters_and_excessive_nesting() {
        assert!(matches!(
            parse_script("set a {unclosed"),
            Err(ScriptError::Syntax { .. })
        ));
        assert!(matches!(
            parse_script("set a \"unclosed"),
            Err(ScriptError::Syntax { .. })
        ));
        assert!(matches!(
            parse_script("set a [expr 1"),
            Err(ScriptError::Syntax { .. })
        ));
        assert!(matches!(
            parse_script("set a {foo}bar"),
            Err(ScriptError::Syntax { .. })
        ));

        let tight = ScriptLimits {
            max_nesting_depth: 2,
            ..ScriptLimits::default()
        };
        assert!(matches!(
            parse_script_with_limits("[a [b [c]]]", &tight),
            Err(ScriptError::LimitExceeded(_))
        ));
    }
}
