// SPDX-License-Identifier: GPL-3.0-or-later
//! What the source editor does to the text beyond typing: indenting, new lines, and commenting out.
//! Places are counted in characters, as the text field counts them.

use std::ops::Range;

/// The bytes of the characters `range` of `text`.
fn bytes(text: &str, range: &Range<usize>) -> Range<usize> {
    let at = |index: usize| {
        let mut places = text.char_indices().map(|(byte, _)| byte);
        places.nth(index).unwrap_or(text.len())
    };
    let start = at(range.start);
    start..at(range.end).max(start)
}

/// Put `new` in the place of the characters `range`. Returns where the cursor goes, behind it.
pub(crate) fn insert(text: &mut String, range: &Range<usize>, new: &str) -> usize {
    text.replace_range(bytes(text, range), new);
    range.start.saturating_add(new.chars().count())
}

/// One step of indentation, as the file has it.
pub(crate) fn indent_unit(text: &str) -> &'static str {
    if text.lines().any(|line| line.starts_with('\t')) {
        "\t"
    } else {
        "  "
    }
}

/// The bytes of the whole lines that the characters `range` touch.
fn whole_lines(text: &str, range: &Range<usize>) -> Range<usize> {
    let chosen = bytes(text, range);
    let start = text
        .get(..chosen.start)
        .and_then(|before| before.rfind('\n'))
        .map_or(0, |at| at + 1);
    // A selection that ends at the start of a line does not hold that line.
    let last = if chosen.end > chosen.start {
        chosen.end.saturating_sub(1)
    } else {
        chosen.end
    };
    let end = text
        .get(last..)
        .and_then(|rest| rest.find('\n'))
        .map_or(text.len(), |at| last + at);
    start..end
}

/// Change every line that the characters `range` touch with `change`. Returns the selection after.
fn change_lines(
    text: &mut String,
    range: &Range<usize>,
    change: impl Fn(&str) -> String,
) -> Range<usize> {
    let Range { start, end } = whole_lines(text, range);
    let Some(old) = text.get(start..end).map(str::to_owned) else {
        return range.clone();
    };
    let new = old.split('\n').map(change).collect::<Vec<_>>().join("\n");
    let first = text.get(..start).map_or(0, |before| before.chars().count());
    let (before, after) = (old.chars().count(), new.chars().count());
    text.replace_range(start..end, &new);
    if range.is_empty() {
        let at = (range.start.saturating_add(after)).saturating_sub(before);
        return at.max(first)..at.max(first);
    }
    first..first.saturating_add(after)
}

/// Move the lines in `range` one step to the right, or back.
pub(crate) fn indent(text: &mut String, range: &Range<usize>, back: bool) -> Range<usize> {
    let unit = indent_unit(text);
    change_lines(text, range, |line| {
        if back {
            let cut = line.strip_prefix(unit).or_else(|| line.strip_prefix(' '));
            cut.unwrap_or(line).to_owned()
        } else if line.trim().is_empty() {
            line.to_owned()
        } else {
            format!("{unit}{line}")
        }
    })
}

/// Comment the lines in `range` out with `mark`, or take that back when they all are.
pub(crate) fn toggle_comment(text: &mut String, range: &Range<usize>, mark: &str) -> Range<usize> {
    let lines = text.get(whole_lines(text, range)).unwrap_or_default();
    let all = lines
        .lines()
        .map(str::trim_start)
        .all(|line| line.is_empty() || line.starts_with(mark));
    change_lines(text, range, |line| {
        let body = line.trim_start();
        let space = line.get(..line.len() - body.len()).unwrap_or_default();
        if body.is_empty() {
            line.to_owned()
        } else if all {
            let body = body.strip_prefix(mark).unwrap_or(body);
            format!("{space}{}", body.strip_prefix(' ').unwrap_or(body))
        } else {
            format!("{space}{mark} {body}")
        }
    })
}

/// Start a new line at `range`, as far in as the line before, and one step more after a word that
/// opens a block. Returns where the cursor goes.
pub(crate) fn new_line(text: &mut String, range: &Range<usize>) -> usize {
    let start = bytes(text, range).start;
    let line = text
        .get(..start)
        .and_then(|before| before.rsplit('\n').next())
        .unwrap_or_default();
    let body = line.trim_start();
    let space = line.get(..line.len() - body.len()).unwrap_or_default();
    let last = body
        .trim_end()
        .rsplit(|c: char| !(c.is_alphanumeric() || c == '_' || c == '('))
        .next();
    let last = last.unwrap_or_default().to_ascii_lowercase();
    // Python opens a block with a colon.
    let opens = body.trim_end().ends_with(':')
        || last.ends_with('(')
        || matches!(
            last.as_str(),
            "begin" | "then" | "is" | "loop" | "generate" | "fork" | "else"
        );
    let step = if opens { indent_unit(text) } else { "" };
    let new = format!("\n{space}{step}");
    insert(text, range, &new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_indented_commented_and_put_back() {
        let source = "always @(*) begin\n  a = b; // µ\n\n  c = d;\nend\n";
        let mut text = source.to_owned();
        // From inside the second line to the start of the last one.
        let chosen = 20..source.find("end\n").unwrap_or(0) - 1;
        let chosen = indent(&mut text, &chosen, false);
        assert_eq!(
            text,
            "always @(*) begin\n    a = b; // µ\n\n    c = d;\nend\n"
        );
        let chosen = indent(&mut text, &chosen, true);
        assert_eq!(text, source);
        let chosen = toggle_comment(&mut text, &chosen, "//");
        assert_eq!(
            text,
            "always @(*) begin\n  // a = b; // µ\n\n  // c = d;\nend\n"
        );
        toggle_comment(&mut text, &chosen, "//");
        assert_eq!(text, source);
    }

    #[test]
    fn a_new_line_follows_the_one_before() {
        let mut text = "  if (a) begin".to_owned();
        let at = new_line(&mut text, &(14..14));
        assert_eq!(text, "  if (a) begin\n    ");
        assert_eq!(at, text.chars().count());
        let mut text = "\tq <= µ;x".to_owned();
        assert_eq!(new_line(&mut text, &(8..9)), 10);
        assert_eq!(text, "\tq <= µ;\n\t");
    }
}
