// SPDX-License-Identifier: GPL-3.0-or-later
//! Joining a model file's physical lines into logical SPICE lines.
//!
//! A SPICE card may continue on following lines that start with `+`, and comment
//! lines (`*`) may sit between the pieces. Inline comments start with `;` (common in
//! vendor files), `$` after whitespace (ngspice) or `//`. Every logical line keeps
//! the number of its first physical line so messages can name the line a user sees.

/// One logical SPICE line with comments removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogicalLine {
    /// 1-based number of the first physical line.
    pub line: usize,
    /// 1-based number of the last physical line (the last continuation).
    pub last_line: usize,
    /// The card with continuations joined by a single space and comments removed.
    pub text: String,
}

/// A full-line comment, kept for reading pin descriptions written above a `.subckt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentLine {
    pub line: usize,
    /// The comment text without the leading `*`.
    pub text: String,
}

/// Logical lines and comments of one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SplitFile {
    pub lines: Vec<LogicalLine>,
    pub comments: Vec<CommentLine>,
}

/// Remove an inline comment from one physical line.
#[must_use]
pub fn strip_inline_comment(raw: &str) -> &str {
    let mut cut = raw.len();
    let bytes = raw.as_bytes();
    let mut in_quote = false;
    for (idx, ch) in raw.char_indices() {
        match ch {
            '"' | '\'' => in_quote = !in_quote,
            ';' if !in_quote => {
                cut = idx;
                break;
            }
            '$' if !in_quote => {
                let after_space = idx == 0
                    || bytes
                        .get(idx.wrapping_sub(1))
                        .is_some_and(u8::is_ascii_whitespace);
                if after_space {
                    cut = idx;
                    break;
                }
            }
            '/' if !in_quote && bytes.get(idx + 1) == Some(&b'/') => {
                cut = idx;
                break;
            }
            _ => {}
        }
    }
    raw.get(..cut).unwrap_or(raw).trim_end()
}

/// Split `text` into logical lines, joining `+` continuations.
#[must_use]
pub fn split_logical(text: &str) -> SplitFile {
    let mut out = SplitFile::default();
    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('*') {
            out.comments.push(CommentLine {
                line: line_no,
                text: rest.to_owned(),
            });
            continue;
        }
        let body = strip_inline_comment(trimmed);
        if body.trim().is_empty() {
            continue;
        }
        if let Some(cont) = body.strip_prefix('+') {
            if let Some(last) = out.lines.last_mut() {
                let piece = cont.trim();
                if !piece.is_empty() {
                    last.text.push(' ');
                    last.text.push_str(piece);
                }
                last.last_line = line_no;
                continue;
            }
        }
        out.lines.push(LogicalLine {
            line: line_no,
            last_line: line_no,
            text: body.trim().to_owned(),
        });
    }
    out
}

/// Split a card into words, keeping `{...}` and `(...)` groups and quoted strings whole
/// and treating `=` as its own word only when it stands alone.
#[must_use]
pub fn words(card: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    for ch in card.chars() {
        if let Some(q) = quote {
            cur.push(ch);
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                cur.push(ch);
            }
            '{' | '(' => {
                depth += 1;
                cur.push(ch);
            }
            '}' | ')' => {
                depth = depth.saturating_sub(1);
                cur.push(ch);
            }
            c if c.is_whitespace() && depth == 0 => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// What [`rewrite_logical`] does with one logical line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineEdit {
    Keep,
    Replace(String),
    /// Keep the line as a comment noting it was removed at import.
    Remove,
}

/// Rewrite `text` line by line. Changed logical lines are written as one physical
/// line; untouched lines, comments and blank lines keep their exact text.
#[must_use]
pub fn rewrite_logical(text: &str, mut edit: impl FnMut(&LogicalLine) -> LineEdit) -> String {
    let split = split_logical(text);
    let mut edits: std::collections::BTreeMap<usize, (usize, LineEdit)> =
        std::collections::BTreeMap::new();
    for line in &split.lines {
        let e = edit(line);
        if e != LineEdit::Keep {
            edits.insert(line.line, (line.last_line, e));
        }
    }
    let mut out = String::with_capacity(text.len() + 64);
    let mut skip_until = 0usize;
    for (idx, raw) in text.lines().enumerate() {
        let n = idx + 1;
        if n <= skip_until {
            if raw.trim_start().starts_with('*') {
                out.push_str(raw);
                out.push('\n');
            }
            continue;
        }
        match edits.get(&n) {
            Some((last, LineEdit::Replace(t))) => {
                skip_until = *last;
                out.push_str(t);
                out.push('\n');
            }
            Some((last, LineEdit::Remove)) => {
                skip_until = *last;
                out.push_str("* (removed at import) ");
                out.push_str(raw.trim());
                out.push('\n');
            }
            _ => {
                out.push_str(raw);
                out.push('\n');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_continuations_across_comments_and_strips_inline_comments() {
        let text = "* header\n.model D1 D(Is=1e-14 ; saturation\n* note\n+ N=1.05 $ ideality\n+ Rs=0.1)\nR1 a b 1k // load\n";
        let split = split_logical(text);
        assert_eq!(split.lines.len(), 2);
        assert_eq!(split.lines[0].text, ".model D1 D(Is=1e-14 N=1.05 Rs=0.1)");
        assert_eq!((split.lines[0].line, split.lines[0].last_line), (2, 5));
        assert_eq!(split.lines[1].text, "R1 a b 1k");
        assert_eq!(split.comments.len(), 2);
        assert_eq!(
            words("E1 a 0 VALUE={ V(x) * 2 } TC=1"),
            vec!["E1", "a", "0", "VALUE={ V(x) * 2 }", "TC=1"]
        );
    }
}
