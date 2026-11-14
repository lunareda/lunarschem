// SPDX-License-Identifier: GPL-3.0-or-later
//! Zero-dependency S-expression AST, parser, and formatter for FerroSchem's
//! native `.fsch` and `.fsym` file formats.
//!
//! Syntax rules:
//! - Lists are parenthesized expressions: `(head arg1 arg2 ...)`.
//! - Quoted strings use `"..."` with C-style escapes (`\"`, `\\`, `\n`, `\r`, `\t`).
//! - Bare atoms are non-empty tokens without whitespace, control characters, or
//!   delimiters (`(`, `)`, `"`, `\`, `;`).
//! - Semicolon comments (`; ...`) run to the end of the line.

use std::fmt;

use crate::{FormatError, ParseLimits};

/// A node in an S-expression syntax tree (`atom` or `(item1 item2 ...)`).
///
/// Used as the intermediate representation for FerroSchem's native `.fsch`
/// and `.fsym` files. Because `Vec<SExp>` allocates its elements on the heap,
/// `SExp` has a known compile-time size even though it is recursive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SExp {
    /// An atomic string token (parsed from either a bare token like `pin` / `-30`
    /// or a `"..."` quoted string literal).
    Atom(String),
    /// A parenthesized list of child S-expressions: `(head arg1 arg2 ...)`.
    List(Vec<SExp>),
}

impl SExp {
    /// Construct an [`SExp::Atom`] from any string-like value.
    #[must_use]
    pub fn atom(value: impl Into<String>) -> Self {
        Self::Atom(value.into())
    }

    /// Construct an [`SExp::List`] from child nodes.
    #[must_use]
    pub const fn list(items: Vec<Self>) -> Self {
        Self::List(items)
    }

    /// Return the inner string slice if this node is an [`SExp::Atom`].
    #[must_use]
    pub fn as_atom(&self) -> Option<&str> {
        match self {
            Self::Atom(value) => Some(value.as_str()),
            Self::List(_) => None,
        }
    }

    /// Return the child slice if this node is an [`SExp::List`].
    #[must_use]
    pub fn as_list(&self) -> Option<&[Self]> {
        match self {
            Self::Atom(_) => None,
            Self::List(items) => Some(items.as_slice()),
        }
    }

    /// Split a tagged list `(head arg1 arg2 ...)` into `(head, &[arg1, arg2, ...])`.
    ///
    /// Returns `None` if the node is an atom, an empty list, or a list whose
    /// first element is itself a nested list rather than an atom tag.
    #[must_use]
    pub fn head_and_tail(&self) -> Option<(&str, &[Self])> {
        let Self::List(items) = self else {
            return None;
        };
        let [Self::Atom(head), tail @ ..] = items.as_slice() else {
            return None;
        };
        Some((head.as_str(), tail))
    }

    /// Find the first direct child list tagged with `name` and return its arguments.
    #[must_use]
    pub fn find_child(&self, name: &str) -> Option<&[Self]> {
        let items = self.as_list()?;
        items.iter().find_map(|child| {
            let (head, tail) = child.head_and_tail()?;
            (head == name).then_some(tail)
        })
    }
}

impl fmt::Display for SExp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_s_exp(f, self)
    }
}

/// Return `true` if `value` can be written unquoted as a bare S-expression atom.
#[must_use]
pub fn is_bare_atom(value: &str) -> bool {
    !value.is_empty()
        && value.chars().all(|ch| {
            !ch.is_whitespace() && !ch.is_control() && !matches!(ch, '(' | ')' | '"' | '\\' | ';')
        })
}

/// Write `value` into `out` enclosed in double quotes with standard escapes.
pub fn write_quoted(out: &mut String, value: &str) {
    let _ = fmt_quoted(out, value);
}

/// Write `value` into `out`, leaving safe tokens bare and quoting everything else.
pub fn write_atom(out: &mut String, value: &str) {
    let _ = fmt_atom(out, value);
}

/// Serialize `s_exp` into `out` in compact single-line S-expression form.
pub fn write_s_exp(out: &mut String, s_exp: &SExp) {
    let _ = fmt_s_exp(out, s_exp);
}

fn fmt_quoted(out: &mut impl fmt::Write, value: &str) -> fmt::Result {
    out.write_char('"')?;
    for ch in value.chars() {
        match ch {
            '\\' => out.write_str("\\\\")?,
            '"' => out.write_str("\\\"")?,
            '\n' => out.write_str("\\n")?,
            '\r' => out.write_str("\\r")?,
            '\t' => out.write_str("\\t")?,
            other => out.write_char(other)?,
        }
    }
    out.write_char('"')
}

fn fmt_atom(out: &mut impl fmt::Write, value: &str) -> fmt::Result {
    if is_bare_atom(value) {
        out.write_str(value)
    } else {
        fmt_quoted(out, value)
    }
}

fn fmt_s_exp(out: &mut impl fmt::Write, s_exp: &SExp) -> fmt::Result {
    match s_exp {
        SExp::Atom(value) => fmt_atom(out, value),
        SExp::List(items) => {
            out.write_char('(')?;
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.write_char(' ')?;
                }
                fmt_s_exp(out, item)?;
            }
            out.write_char(')')
        }
    }
}

/// Parse an S-expression document using [`ParseLimits::DEFAULT`].
pub fn parse_s_exp(text: &str) -> Result<SExp, FormatError> {
    parse_s_exp_with_limits(text, &ParseLimits::DEFAULT)
}

/// Parse an S-expression document while enforcing explicit safety `limits`.
pub fn parse_s_exp_with_limits(text: &str, limits: &ParseLimits) -> Result<SExp, FormatError> {
    if text.len() > limits.max_string_bytes {
        return Err(FormatError::InputTooLarge {
            size: text.len(),
            max: limits.max_string_bytes,
        });
    }

    let mut cursor = SExpCursor {
        rest: text,
        limits,
        nodes_read: 0,
    };

    let root = cursor.parse_value(0)?;
    cursor.skip_ws_and_comments();
    if !cursor.rest.is_empty() {
        return Err(FormatError::Syntax(
            "unexpected trailing tokens after root S-expression".into(),
        ));
    }
    Ok(root)
}

struct SExpCursor<'a> {
    rest: &'a str,
    limits: &'a ParseLimits,
    nodes_read: usize,
}

impl<'a> SExpCursor<'a> {
    fn skip_ws_and_comments(&mut self) {
        loop {
            self.rest = self.rest.trim_start_matches(char::is_whitespace);
            if self.rest.starts_with(';') {
                if let Some(newline_pos) = self.rest.find('\n') {
                    self.rest = &self.rest[newline_pos + 1..];
                } else {
                    self.rest = "";
                }
            } else {
                break;
            }
        }
    }

    fn bump_node_count(&mut self) -> Result<(), FormatError> {
        self.nodes_read = self.nodes_read.saturating_add(1);
        if self.nodes_read > self.limits.max_records {
            return Err(FormatError::InputTooLarge {
                size: self.nodes_read,
                max: self.limits.max_records,
            });
        }
        Ok(())
    }

    fn parse_value(&mut self, depth: usize) -> Result<SExp, FormatError> {
        self.skip_ws_and_comments();
        match self.rest.chars().next() {
            None => Err(FormatError::Syntax(
                "unexpected end of input while expecting S-expression".into(),
            )),
            Some(')') => Err(FormatError::Syntax("unexpected closing ')'".into())),
            Some('(') => {
                if depth >= self.limits.max_nesting_depth {
                    return Err(FormatError::Syntax(format!(
                        "S-expression nesting depth ({}) exceeds maximum allowed ({})",
                        depth + 1,
                        self.limits.max_nesting_depth
                    )));
                }
                self.bump_node_count()?;
                self.rest = &self.rest[1..];

                let mut items = Vec::new();
                loop {
                    self.skip_ws_and_comments();
                    if self.rest.starts_with(')') {
                        self.rest = &self.rest[1..];
                        return Ok(SExp::List(items));
                    }
                    if self.rest.is_empty() {
                        return Err(FormatError::Syntax("unclosed '(' in S-expression".into()));
                    }
                    items.push(self.parse_value(depth + 1)?);
                }
            }
            Some('"') => {
                self.bump_node_count()?;
                self.parse_quoted_string()
            }
            Some(_) => {
                self.bump_node_count()?;
                self.parse_bare_atom()
            }
        }
    }

    fn parse_quoted_string(&mut self) -> Result<SExp, FormatError> {
        self.rest = &self.rest[1..];
        let mut out = String::new();
        let mut escaped = false;

        for (idx, ch) in self.rest.char_indices() {
            if escaped {
                let unescaped = match ch {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    '\\' => '\\',
                    '"' => '"',
                    other => other,
                };
                out.push(unescaped);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                self.rest = &self.rest[idx + ch.len_utf8()..];
                return Ok(SExp::Atom(out));
            } else {
                out.push(ch);
            }

            if out.len() > self.limits.max_string_bytes {
                return Err(FormatError::InputTooLarge {
                    size: out.len(),
                    max: self.limits.max_string_bytes,
                });
            }
        }

        Err(FormatError::Syntax(
            "unclosed quoted string in S-expression".into(),
        ))
    }

    fn parse_bare_atom(&mut self) -> Result<SExp, FormatError> {
        let end = self
            .rest
            .char_indices()
            .find_map(|(idx, ch)| {
                (ch.is_whitespace()
                    || ch.is_control()
                    || matches!(ch, '(' | ')' | '"' | '\\' | ';'))
                .then_some(idx)
            })
            .unwrap_or(self.rest.len());

        let token = &self.rest[..end];
        self.rest = &self.rest[end..];
        if token.is_empty() {
            return Err(FormatError::Syntax(
                "unexpected character in S-expression".into(),
            ));
        }

        Ok(SExp::Atom(token.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_queries_nested_s_expression() -> Result<(), FormatError> {
        let input = r#"
            ; FerroSchem symbol preview
            (ferroschem_sym
              (version 1) ; schema version
              (pin "P" (dir inout) (at 0 -30))
              (line (layer symbol_body) (from 0 20) (to 0 30)))
        "#;

        let root = parse_s_exp(input)?;
        let (head, children) = root
            .head_and_tail()
            .ok_or_else(|| FormatError::Syntax("expected list root".into()))?;
        assert_eq!(head, "ferroschem_sym");
        assert_eq!(children.len(), 3);

        let version = root
            .find_child("version")
            .ok_or_else(|| FormatError::Syntax("missing version".into()))?;
        assert_eq!(version.first().and_then(SExp::as_atom), Some("1"));

        let pin = root
            .find_child("pin")
            .ok_or_else(|| FormatError::Syntax("missing pin".into()))?;
        assert_eq!(pin.first().and_then(SExp::as_atom), Some("P"));
        assert!(pin[1].as_list().is_some());
        Ok(())
    }

    #[test]
    fn round_trips_atoms_with_escapes_and_special_chars() -> Result<(), FormatError> {
        let s_exp = SExp::list(vec![
            SExp::atom("test"),
            SExp::atom(""),
            SExp::atom("plain_token"),
            SExp::atom("two words"),
            SExp::atom("line1\nline2\tindent"),
            SExp::atom(r#"quote "here" and \backslash"#),
            SExp::atom("(parens);comment"),
            SExp::list(vec![SExp::atom("empty_list"), SExp::list(vec![])]),
        ]);

        let text = s_exp.to_string();
        let reparsed = parse_s_exp(&text)?;
        assert_eq!(reparsed, s_exp);
        Ok(())
    }

    #[test]
    fn enforces_parse_limits_and_rejects_malformed_input() {
        assert!(matches!(parse_s_exp(""), Err(FormatError::Syntax(_))));
        assert!(matches!(parse_s_exp(")"), Err(FormatError::Syntax(_))));
        assert!(matches!(parse_s_exp("(a (b)"), Err(FormatError::Syntax(_))));
        assert!(matches!(
            parse_s_exp("(a \"unclosed)"),
            Err(FormatError::Syntax(_))
        ));
        assert!(matches!(
            parse_s_exp("(a) trailing"),
            Err(FormatError::Syntax(_))
        ));

        let tight_depth = ParseLimits {
            max_nesting_depth: 2,
            ..ParseLimits::DEFAULT
        };
        assert!(parse_s_exp_with_limits("(a (b))", &tight_depth).is_ok());
        assert!(matches!(
            parse_s_exp_with_limits("(a (b (c)))", &tight_depth),
            Err(FormatError::Syntax(_))
        ));

        let tight_records = ParseLimits {
            max_records: 3,
            ..ParseLimits::DEFAULT
        };
        assert!(parse_s_exp_with_limits("(a b)", &tight_records).is_ok());
        assert!(matches!(
            parse_s_exp_with_limits("(a b c)", &tight_records),
            Err(FormatError::InputTooLarge { .. })
        ));
    }
}
