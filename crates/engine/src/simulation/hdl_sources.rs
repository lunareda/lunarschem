// SPDX-License-Identifier: GPL-3.0-or-later
//! The Verilog and VHDL sources that an app has open, for commands that name no files (ADR 0042).
//!
//! The app keeps the texts, as they are in its tabs, and lends them to the session. An agent lists and reads
//! them, and edits them with `hdl.source.edit`: staged for review like an edit of the schematic, and then
//! handed back to the app, which puts it into the tab, unsaved.

use std::collections::BTreeSet;

use ferroschem_hdl::{HdlFile, HdlLanguage, MAX_SOURCE_BYTES, check_relative_path, is_python};
use serde::Serialize;
use serde_json::{Value, json};

use super::hdl::{invalid, optional_string};
use crate::registry::CommandMeta;
use crate::{EngineError, Session, parse_u32_param};

/// Most lines one `hdl.source.read` returns.
const MAX_READ_LINES: u32 = 2_000;
/// Longest text one returns, which fits into what an assistant gets of an answer.
const MAX_READ_BYTES: usize = 24 * 1024;
/// Most changed lines kept for a review.
const MAX_REVIEW_LINES: usize = 400;
/// Unchanged lines shown around a change.
const AROUND: usize = 2;
/// Two texts whose differing parts have more line pairs than this are compared as a whole.
const MAX_LINE_PAIRS: usize = 4_000_000;

/// The digital commands that an assistant may use: they read the open sources, check them, run their
/// tests, and stage edits.
const FOR_ASSISTANT: [&str; 10] = [
    "hdl.sim.status",
    "hdl.sources.list",
    "hdl.source.read",
    EDIT,
    "hdl.inspect",
    "hdl.outline",
    "hdl.definition",
    "hdl.lint",
    "hdl.sim.run",
    "hdl.test.run",
];
/// What an assistant may pass to them. Folders, files of its own and `trusted` stay with the user.
const PARAMS_FOR_ASSISTANT: [&str; 18] = [
    "path",
    "text",
    "edits",
    "from_line",
    "lines",
    "module",
    "line",
    "column",
    "name",
    "top",
    "tests",
    "simulator",
    "standard",
    "vhdl_standard",
    "defines",
    "end_time",
    "timeout_s",
    "source",
];

const EDIT: &str = "hdl.source.edit";

/// Whether `id` edits a source.
pub(crate) fn edits_sources(id: &str) -> bool {
    id == EDIT
}

pub(crate) fn assistant_may_use(id: &str) -> bool {
    FOR_ASSISTANT.contains(&id)
}

/// Why an assistant may not pass `params` to the digital command `id`.
pub(crate) fn assistant_refusal(id: &str, params: &Value) -> Option<String> {
    let given = params.as_object().filter(|_| id.starts_with("hdl."))?;
    let other = given
        .keys()
        .find(|key| !PARAMS_FOR_ASSISTANT.contains(&key.as_str()))?;
    Some(format!(
        "an AI assistant works with the sources that are open in the app and cannot pass `{other}`"
    ))
}

pub(super) fn metas(
    meta: impl Fn(&'static str, &'static str, Value) -> CommandMeta,
) -> Vec<CommandMeta> {
    let path =
        json!({ "type": "string", "description": "The source, as hdl.sources.list names it" });
    vec![
        meta(
            "hdl.source.read",
            "Read a Verilog or VHDL Source",
            json!({
                "type": "object",
                "properties": {
                    "path": path,
                    "from_line": { "type": "integer", "minimum": 1, "description": "The first line; 1 by default" },
                    "lines": { "type": "integer", "minimum": 1, "maximum": MAX_READ_LINES }
                },
                "required": ["path"]
            }),
        ),
        meta(
            EDIT,
            "Edit a Verilog or VHDL Source",
            json!({
                "type": "object",
                "description": "Changes a source that is open in the app, or makes a new one. Give `edits` for a few places, or `text` for all of it",
                "properties": {
                    "path": path,
                    "edits": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "find": { "type": "string", "description": "Text that is in the source exactly once, with enough around it" },
                                "replace": { "type": "string" }
                            },
                            "required": ["find", "replace"]
                        }
                    },
                    "text": { "type": "string", "description": "The whole new text" }
                },
                "required": ["path"]
            }),
        ),
    ]
}

/// The sources lent by the app.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LentSources {
    pub(crate) files: Vec<HdlFile>,
    /// Those with edits that the app has not taken yet.
    edited: BTreeSet<String>,
}

impl LentSources {
    fn text(&self, path: &str) -> Option<&str> {
        let file = self.files.iter().find(|file| file.path == path);
        file.map(|file| file.text.as_str())
    }

    /// What was done to the sources since `before`.
    pub(crate) fn changes_since(&self, before: &Self) -> Vec<SourceChange> {
        let changed = self.files.iter().filter_map(|file| {
            let was = before.text(&file.path);
            (was != Some(&file.text)).then(|| SourceChange::new(&file.path, was, &file.text))
        });
        changed.collect()
    }

    /// Whether `change` starts from what is there now.
    pub(crate) fn fits(&self, change: &SourceChange) -> bool {
        self.text(&change.path) == change.before.as_deref()
    }
}

/// What an edit does to one source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceChange {
    pub path: String,
    /// It is a new file.
    pub created: bool,
    pub added: usize,
    pub removed: usize,
    /// The changed lines with those around them, as in a unified diff: each starts with `+`, `-` or a space,
    /// and `...` stands for lines left out.
    pub lines: Vec<String>,
    #[serde(skip)]
    before: Option<String>,
}

impl SourceChange {
    fn new(path: &str, before: Option<&str>, after: &str) -> Self {
        let diff = line_diff(before.unwrap_or_default(), after);
        let count = |sign: char| diff.iter().filter(|(s, _)| *s == sign).count();
        Self {
            path: path.to_owned(),
            created: before.is_none(),
            added: count('+'),
            removed: count('-'),
            lines: hunks(&diff),
            before: before.map(str::to_owned),
        }
    }

    /// In a few words: `rtl/timer.v: 3 lines added, 1 removed`.
    #[must_use]
    pub fn summary(&self) -> String {
        if self.created {
            return format!("{}: new, {} lines", self.path, self.added);
        }
        let ending = if self.added == 1 { "" } else { "s" };
        format!(
            "{}: {} line{ending} added, {} removed",
            self.path, self.added, self.removed
        )
    }
}

/// Both texts line by line, each with `+`, `-` or a space.
fn line_diff<'a>(before: &'a str, after: &'a str) -> Vec<(char, &'a str)> {
    let (a, b): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let same = |(x, y): &(&&str, &&str)| x == y;
    let start = a.iter().zip(&b).take_while(same).count();
    let rest = (a.len().min(b.len())).saturating_sub(start);
    let end = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(rest)
        .take_while(same)
        .count();
    let part = |of: &[&'a str]| -> Vec<&'a str> {
        of.get(start..of.len() - end).unwrap_or_default().to_vec()
    };
    let (old, new) = (part(&a), part(&b));
    let kept = |lines: Option<&[&'a str]>| -> Vec<(char, &'a str)> {
        lines
            .unwrap_or_default()
            .iter()
            .map(|line| (' ', *line))
            .collect()
    };
    let mut out = kept(a.get(..start));
    let wide = new.len() + 1;
    if old.len().saturating_mul(new.len()) > MAX_LINE_PAIRS {
        out.extend(old.iter().map(|line| ('-', *line)));
        out.extend(new.iter().map(|line| ('+', *line)));
    } else {
        // How many lines the ends of both have in common, from each pair of places on.
        let mut common = vec![0u32; (old.len() + 1) * wide];
        let at =
            |common: &[u32], i: usize, j: usize| common.get(i * wide + j).copied().unwrap_or(0);
        for i in (0..old.len()).rev() {
            for j in (0..new.len()).rev() {
                let best = if old.get(i) == new.get(j) {
                    at(&common, i + 1, j + 1) + 1
                } else {
                    at(&common, i + 1, j).max(at(&common, i, j + 1))
                };
                if let Some(cell) = common.get_mut(i * wide + j) {
                    *cell = best;
                }
            }
        }
        let (mut i, mut j) = (0, 0);
        loop {
            match (old.get(i), new.get(j)) {
                (Some(x), Some(y)) if x == y => {
                    out.push((' ', x));
                    (i, j) = (i + 1, j + 1);
                }
                (Some(x), y) if y.is_none() || at(&common, i + 1, j) >= at(&common, i, j + 1) => {
                    out.push(('-', x));
                    i += 1;
                }
                (_, Some(y)) => {
                    out.push(('+', y));
                    j += 1;
                }
                _ => break,
            }
        }
    }
    out.extend(kept(a.get(a.len() - end..)));
    out
}

/// The changes in `diff` with a few lines around them.
fn hunks(diff: &[(char, &str)]) -> Vec<String> {
    let changed: Vec<usize> = (0..diff.len())
        .filter(|&at| diff.get(at).is_some_and(|(sign, _)| *sign != ' '))
        .collect();
    let near = |at: usize| {
        let next = changed.partition_point(|&c| c + AROUND < at);
        changed.get(next).is_some_and(|&c| c <= at + AROUND)
    };
    let mut out: Vec<String> = Vec::new();
    let mut last = None;
    for (at, (sign, line)) in diff.iter().enumerate() {
        if !near(at) {
            continue;
        }
        if out.len() >= MAX_REVIEW_LINES {
            out.push("...".to_owned());
            break;
        }
        if last.map_or(at > 0, |last| last + 1 != at) {
            out.push("...".to_owned());
        }
        out.push(format!("{sign}{line}"));
        last = Some(at);
    }
    out
}

impl Session {
    /// Lend the sources that the app has open. Edits not taken with [`Self::take_source_edits`] are lost.
    pub fn lend_sources(&mut self, files: Vec<HdlFile>) {
        self.lent_sources = LentSources {
            files,
            edited: BTreeSet::new(),
        };
    }

    /// The sources lent last, with the edits since.
    #[must_use]
    pub fn lent_sources(&self) -> &[HdlFile] {
        &self.lent_sources.files
    }

    /// The sources that commands edited since the last call, for the app to put into their tabs.
    pub fn take_source_edits(&mut self) -> Vec<HdlFile> {
        let edited = std::mem::take(&mut self.lent_sources.edited);
        let files = self.lent_sources.files.iter();
        files
            .filter(|file| edited.contains(&file.path))
            .cloned()
            .collect()
    }

    pub(super) fn cmd_hdl_source_read(&self, params: &Value) -> Result<Value, EngineError> {
        let path = optional_string(params, "path")?.ok_or_else(|| invalid("give `path`"))?;
        let text = self.lent_text(&path)?;
        let from = parse_u32_param(params, "from_line", 1)?.max(1);
        let lines = parse_u32_param(params, "lines", MAX_READ_LINES)?.min(MAX_READ_LINES);
        let mut bytes = 0;
        let part = text.lines().skip(from as usize - 1).take(lines as usize);
        let part: Vec<&str> = part
            .take_while(|line| {
                let first = bytes == 0;
                bytes += line.len() + 1;
                first || bytes <= MAX_READ_BYTES
            })
            .collect();
        Ok(json!({
            "path": path,
            "from_line": from,
            "lines": part.len(),
            "of_lines": text.lines().count(),
            "text": part.join("\n"),
        }))
    }

    fn lent_text(&self, path: &str) -> Result<&str, EngineError> {
        self.lent_sources.text(path).ok_or_else(|| {
            let files = self.lent_sources.files.iter();
            let names: Vec<&str> = files.map(|file| file.path.as_str()).take(20).collect();
            invalid(if names.is_empty() {
                "no Verilog or VHDL source is open".to_owned()
            } else {
                format!("no source `{path}` is open; there are {}", names.join(", "))
            })
        })
    }

    pub(super) fn cmd_hdl_source_edit(&mut self, params: &Value) -> Result<Value, EngineError> {
        let path = optional_string(params, "path")?.ok_or_else(|| invalid("give `path`"))?;
        check_relative_path(&path)?;
        let whole = params.get("text").and_then(Value::as_str);
        let edits = params.get("edits").and_then(Value::as_array);
        let text = match (whole, edits) {
            (Some(text), None) => text.to_owned(),
            (None, Some(edits)) if !edits.is_empty() => {
                let mut text = self.lent_text(&path)?.to_owned();
                for (at, edit) in edits.iter().enumerate() {
                    let part = |key: &str| edit.get(key).and_then(Value::as_str);
                    let (Some(find), Some(replace)) = (part("find"), part("replace")) else {
                        return Err(invalid(
                            "each of `edits` needs the texts `find` and `replace`",
                        ));
                    };
                    let places = if find.is_empty() {
                        0
                    } else {
                        text.matches(find).count()
                    };
                    if places != 1 {
                        return Err(invalid(format!(
                            "`find` of edit {} is {places} times in {path}; it must be there exactly once",
                            at + 1
                        )));
                    }
                    text = text.replacen(find, replace, 1);
                }
                text
            }
            _ => return Err(invalid("give either `edits` or `text`")),
        };
        if text.len() > MAX_SOURCE_BYTES {
            return Err(invalid(format!(
                "a source has at most {MAX_SOURCE_BYTES} bytes"
            )));
        }
        let known = self.lent_sources.files.iter_mut().find(|f| f.path == path);
        let before = known.as_ref().map(|file| file.text.clone());
        match known {
            Some(file) => file.text.clone_from(&text),
            None if HdlLanguage::from_path(&path).is_some() || is_python(&path) => {
                let text = text.clone();
                self.lent_sources.files.push(HdlFile {
                    path: path.clone(),
                    text,
                });
            }
            None => return Err(invalid("a new source ends in .v, .sv, .vhd or .py")),
        }
        let change = SourceChange::new(&path, before.as_deref(), &text);
        if before.as_ref() != Some(&text) {
            self.lent_sources.edited.insert(path);
            self.bump_revision();
        }
        serde_json::to_value(&change).map_err(|e| invalid(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use ferroschem_hdl::HdlFile;
    use serde_json::json;

    use super::line_diff;
    use crate::{EngineError, Session};

    const TIMER: &str = "module timer(input clk, output done);\n  reg [3:0] ticks;\n  always @(posedge clk)\n    ticks <= ticks + 1;\n  assign done = ticks == 5;\nendmodule\n";

    fn session() -> Session {
        let mut s = Session::new();
        let path = "rtl/timer.v".to_owned();
        let text = TIMER.to_owned();
        s.lend_sources(vec![HdlFile { path, text }]);
        s
    }

    /// An assistant's edit waits for a yes, is refused when the text changed since, and is then handed to the
    /// app once.
    #[test]
    fn an_edit_of_a_source_is_reviewed_first() -> Result<(), EngineError> {
        let mut s = session();
        let edit = json!({ "path": "rtl/timer.v", "edits": [{ "find": "ticks == 5", "replace": "ticks == 9" }] });
        let batch = json!({ "source": "ai", "label": "Longer", "commands": [{ "id": "hdl.source.edit", "params": edit }] });
        s.execute("edit.batch", &batch)?;
        assert!(s.take_source_edits().is_empty());
        let proposal = s
            .proposals()
            .front()
            .ok_or(EngineError::InvalidParams("none staged".into()))?;
        let change = proposal.sources.first();
        let change = change.ok_or(EngineError::InvalidParams("no change".into()))?;
        assert_eq!((change.added, change.removed), (1, 1));
        assert_eq!(change.lines.first().map(String::as_str), Some("..."));
        let new = "+  assign done = ticks == 9;".to_owned();
        assert!(change.lines.contains(&new), "{:?}", change.lines);

        // The user goes on typing: the edit is stale. A changed schematic does not matter to it.
        let id = proposal.id;
        s.execute("sch.wire.add", &json!({ "a": [0, 0], "b": [100, 0] }))?;
        let typed = HdlFile {
            path: "rtl/timer.v".to_owned(),
            text: format!("// mine\n{TIMER}"),
        };
        s.lend_sources(vec![typed]);
        assert!(
            s.execute("ai.proposal.approve", &json!({ "id": id }))
                .is_err()
        );
        s.lend_sources(vec![HdlFile {
            path: "rtl/timer.v".to_owned(),
            text: TIMER.to_owned(),
        }]);
        s.execute("ai.proposal.approve", &json!({ "id": id }))?;
        let edited = s.take_source_edits();
        assert!(matches!(edited.as_slice(), [f] if f.text.contains("ticks == 9")));
        assert!(s.take_source_edits().is_empty());
        Ok(())
    }

    /// Nothing is left of a batch that fails, and an edit that could mean two places is refused.
    #[test]
    fn a_failed_batch_leaves_the_sources_alone() {
        let mut s = session();
        let good = json!({ "id": "hdl.source.edit", "params": { "path": "rtl/new.v", "text": "module x; endmodule\n" } });
        let twice = json!({ "id": "hdl.source.edit", "params": { "path": "rtl/timer.v", "edits": [{ "find": "ticks", "replace": "t" }] } });
        assert!(
            s.execute("edit.batch", &json!({ "commands": [good, twice] }))
                .is_err()
        );
        assert!(s.take_source_edits().is_empty());
        assert_eq!(s.lent_sources().len(), 1);
    }

    #[test]
    fn a_diff_has_every_line_of_both_texts() {
        let (a, b) = ("a\nb\nc\nd\ne\n", "a\nc\nx\nd\ny\ne\n");
        let diff = line_diff(a, b);
        let side = |leave: char| {
            let lines = diff.iter().filter(|(sign, _)| *sign != leave);
            lines
                .map(|(_, line)| format!("{line}\n"))
                .collect::<String>()
        };
        assert_eq!((side('+').as_str(), side('-').as_str()), (a, b));
        assert_eq!(diff.iter().filter(|(sign, _)| *sign != ' ').count(), 3);
    }
}
