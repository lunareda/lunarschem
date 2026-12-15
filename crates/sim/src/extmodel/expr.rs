// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding and rewriting function calls inside SPICE expressions.
//!
//! Conversions such as `IF(c, a, b)` to `((c) ? (a) : (b))` need the exact text of
//! each argument, with nested parentheses kept together. [`find_calls`] walks a
//! line and yields each call of a named function with its argument ranges;
//! [`rewrite_calls`] replaces them, outermost first, until none is left.

/// The most rewrites [`rewrite_calls`] does on one line, so a hostile file cannot
/// make it loop for long.
const MAX_REWRITES_PER_LINE: usize = 256;

/// One function call found in a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// Lower-case function name.
    pub name: String,
    /// Byte offset of the first letter of the name.
    pub start: usize,
    /// Byte offset just past the closing parenthesis.
    pub end: usize,
    /// Each argument's text, trimmed.
    pub args: Vec<String>,
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.'
}

/// Every call in `text` of a function named in `names` (compared without case).
pub fn find_calls<'a>(text: &'a str, names: &'a [&'a str]) -> impl Iterator<Item = Call> + 'a {
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    std::iter::from_fn(move || {
        while pos < bytes.len() {
            let start = pos;
            let b = *bytes.get(pos)?;
            if !(b.is_ascii_alphabetic() || b == b'_')
                || (start > 0 && bytes.get(start - 1).copied().is_some_and(is_ident))
            {
                pos += 1;
                continue;
            }
            let mut end = start;
            while bytes.get(end).copied().is_some_and(is_ident) {
                end += 1;
            }
            let mut open = end;
            while bytes.get(open) == Some(&b' ') {
                open += 1;
            }
            let name = text.get(start..end).unwrap_or("").to_ascii_lowercase();
            pos = end.max(start + 1);
            if bytes.get(open) != Some(&b'(')
                || !names.iter().any(|n| n.eq_ignore_ascii_case(&name))
            {
                continue;
            }
            if let Some((args, close)) = split_args(text, open) {
                return Some(Call {
                    name,
                    start,
                    end: close + 1,
                    args,
                });
            }
        }
        None
    })
}

/// Arguments of the call whose `(` is at `open`, and the index of its `)`.
fn split_args(text: &str, open: usize) -> Option<(Vec<String>, usize)> {
    let mut depth = 0usize;
    let mut args = Vec::new();
    let mut arg_start = open + 1;
    for (off, ch) in text.get(open..)?.char_indices() {
        let idx = open + off;
        match ch {
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    args.push(text.get(arg_start..idx)?.trim().to_owned());
                    return Some((args, idx));
                }
            }
            ',' if depth == 1 => {
                args.push(text.get(arg_start..idx)?.trim().to_owned());
                arg_start = idx + 1;
            }
            _ => {}
        }
    }
    None
}

/// Replace calls of the functions in `names` with what `rewrite` returns, repeating
/// until none is left or `rewrite` declines (returns `None`) every remaining call.
/// Returns `None` when nothing changed.
pub fn rewrite_calls(
    text: &str,
    names: &[&str],
    mut rewrite: impl FnMut(&Call) -> Option<String>,
) -> Option<String> {
    let mut current = text.to_owned();
    let mut changed = false;
    for _ in 0..MAX_REWRITES_PER_LINE {
        let mut replaced = false;
        let calls: Vec<Call> = find_calls(&current, names).collect();
        for call in calls {
            if let Some(new) = rewrite(&call) {
                let mut next = String::with_capacity(current.len() + new.len());
                next.push_str(current.get(..call.start).unwrap_or(""));
                next.push_str(&new);
                next.push_str(current.get(call.end..).unwrap_or(""));
                current = next;
                replaced = true;
                changed = true;
                break;
            }
        }
        if !replaced {
            break;
        }
    }
    changed.then_some(current)
}

/// Names of functions called anywhere in `text` (lower-case, deduplicated, in order).
#[must_use]
pub fn called_functions(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes.get(i).copied().unwrap_or(b' ');
        // `%vd(a b)` is an XSPICE port type, not a call.
        if (b.is_ascii_alphabetic() || b == b'_')
            && !(i > 0
                && bytes
                    .get(i - 1)
                    .copied()
                    .is_some_and(|p| is_ident(p) || p == b'%'))
        {
            let start = i;
            while bytes.get(i).copied().is_some_and(is_ident) {
                i += 1;
            }
            let mut j = i;
            while bytes.get(j) == Some(&b' ') {
                j += 1;
            }
            if bytes.get(j) == Some(&b'(') {
                let name = text.get(start..i).unwrap_or("").to_ascii_lowercase();
                if !out.contains(&name) {
                    out.push(name);
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_nested_calls_and_respects_word_boundaries() {
        let text = "B1 o 0 V={IF(V(a)>1, if(V(b)>0,1,2), vlimit(3))}";
        let out = rewrite_calls(text, &["if"], |c| {
            let [cond, a, b] = c.args.as_slice() else {
                return None;
            };
            Some(format!("(({cond}) ? ({a}) : ({b}))"))
        });
        assert_eq!(
            out.as_deref(),
            Some("B1 o 0 V={((V(a)>1) ? (((V(b)>0) ? (1) : (2))) : (vlimit(3)))}")
        );
        assert_eq!(
            called_functions("x = sqrt(V(a)) + vlimit (2)"),
            vec!["sqrt", "v", "vlimit"]
        );
    }
}
