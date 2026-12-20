// SPDX-License-Identifier: GPL-3.0-or-later
//! Magic batch scripts, and telling a finished run from one that only looks finished.
//!
//! Magic is driven by Tcl. Its batch mode has three habits to guard against: it carries on after an
//! error in the script, it makes up an empty cell when a file is missing, and it keeps what it could read
//! of a broken GDSII file. So our scripts write their results to a file that ends in `done` only when every
//! step worked, and the log is searched for the messages of the other two.

use crate::files::{LayoutFormat, LayoutSource};
use crate::host::{LOG_CUT, Tool, ToolHost, ToolOutput, ToolRequest};
use crate::{Pdk, VerifyError};

/// Results file every script writes.
pub(crate) const RESULT: &str = "ferroschem_result.txt";

/// Messages that mean Magic worked on less than the whole layout.
const INCOMPLETE: &[&str] = &[
    "couldn't be read",
    "could not be read",
    "couldn't be found",
    "Error while reading cell",
    "Cannot open",
    "Unexpected EOF",
    "Unexpected record type",
];

/// A word for Tcl: braces keep `$`, `[` and spaces from being interpreted.
///
/// # Errors
/// For characters that end or escape the braces.
pub(crate) fn tcl_word(text: &str) -> Result<String, VerifyError> {
    if text.is_empty() || text.contains(['{', '}', '\\', '\n', '\r', '\0']) {
        return Err(VerifyError::Invalid(format!(
            "`{}` cannot be used as a cell name in Magic",
            text.escape_debug()
        )));
    }
    Ok(format!("{{{text}}}"))
}

/// Steps that load `cell` and stop with an error when anything is off.
pub(crate) fn load_steps(
    source: &LayoutSource,
    pdk: &Pdk,
    cell: &str,
    flatten_small_cells: bool,
) -> Result<String, VerifyError> {
    source.require_uncompressed()?;
    let word = tcl_word(cell)?;
    let tech = tcl_word(&pdk.tech)?;
    let load = match source.format {
        LayoutFormat::Gds if flatten_small_cells => {
            // As the PDKs' own DRC scripts do: contacts in cells of their own only pass when merged
            // with their surroundings.
            "gds flatglob *__example_*\ngds flatten true\ngds read design.gds".to_owned()
        }
        LayoutFormat::Gds => "gds read design.gds".to_owned(),
        LayoutFormat::Mag => "path search \"./design [path search]\"".to_owned(),
    };
    let known = match source.format {
        LayoutFormat::Gds => format!(
            "if {{[lsearch -exact [cellname list allcells] {word}] < 0}} {{ error \"no such cell in the layout\" }}\n"
        ),
        LayoutFormat::Mag => String::new(),
    };
    Ok(format!(
        "if {{[tech name] ne {tech}}} {{ error \"technology [tech name] is loaded instead of the PDK's\" }}\n\
         {load}\n{known}load {word}\nselect top cell\nexpand\n\
         set fs_box [box values]\n\
         if {{$fs_box eq \"0 0 1 1\"}} {{ error \"the cell is empty\" }}\n\
         if {{[lindex $fs_box 0] == [lindex $fs_box 2] || [lindex $fs_box 1] == [lindex $fs_box 3]}} {{ error \"the cell is empty\" }}\n"
    ))
}

/// Run `steps` in Magic. The channel `$fs_out` writes to [`RESULT`].
pub(crate) fn run(
    host: &dyn ToolHost,
    source: &LayoutSource,
    pdk: &Pdk,
    steps: &str,
    outputs: &[&str],
    timeout_ms: u64,
) -> Result<ToolOutput, VerifyError> {
    let rc = pdk.magic_rc.as_deref().ok_or_else(|| {
        VerifyError::Invalid(format!("PDK `{}` has no Magic start-up file", pdk.name))
    })?;
    let script = format!(
        "crashbackups stop\n\
         set fs_out [open {RESULT} w]\n\
         if {{[catch {{\n{steps}\n}} fs_error]}} {{\n\
         puts $fs_out \"error\\t[string map {{\\n {{ }}}} $fs_error]\"\n}} else {{\nputs $fs_out done\n}}\n\
         close $fs_out\nquit -noprompt\n"
    );
    let mut request = ToolRequest::new(Tool::Magic);
    request.timeout_ms = timeout_ms;
    request.args = ["-dnull", "-noconsole", "-rcfile", rc, "run.tcl"]
        .map(str::to_owned)
        .to_vec();
    request.env = [
        ("PDK_ROOT", pdk.root.clone()),
        ("PDK", pdk.name.clone()),
        ("PDKPATH", format!("{}/{}", pdk.root, pdk.name)),
        ("MAGTYPE", "mag".to_owned()),
    ]
    .map(|(k, v)| (k.to_owned(), v))
    .into();
    request.files = vec![("run.tcl".to_owned(), script.into_bytes())];
    request.links = vec![match source.format {
        LayoutFormat::Gds => ("design.gds".to_owned(), source.path.clone()),
        LayoutFormat::Mag => ("design".to_owned(), source.dir.clone()),
    }];
    request.outputs = std::iter::once(RESULT)
        .chain(outputs.iter().copied())
        .map(str::to_owned)
        .collect();
    host.run(&request)
}

/// What a log says about how much of the layout Magic really worked on.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Findings {
    /// Reasons why the run must not be trusted; empty for a complete one.
    pub problems: Vec<String>,
    /// Shapes that Magic skips by design, such as those on layers its technology does not have.
    pub notes: Vec<String>,
}

pub(crate) fn findings(out: &ToolOutput) -> Findings {
    let mut found = Findings::default();
    let result = out.text(RESULT).unwrap_or_default();
    match result.lines().last() {
        Some("done") => {}
        Some(l) if l.starts_with("error\t") => {
            found
                .problems
                .push(l.replacen("error\t", "Magic stopped: ", 1));
        }
        _ => found
            .problems
            .push("Magic ended before the run was complete".to_owned()),
    }
    if out.log.contains(LOG_CUT) {
        // The missing part may hold the one message that matters.
        found
            .problems
            .push("Magic's log is too long to be checked completely".to_owned());
    }
    for line in script_log(&out.log).lines().map(str::trim) {
        if !INCOMPLETE.iter().any(|m| line.contains(m)) {
            continue;
        }
        // Magic calls every remark about a GDSII cell an error.
        let remark = line
            .strip_prefix("Error while reading cell ")
            .and_then(|l| l.split_once("): "));
        let (list, text) = match remark {
            // KLayout's own notes, stored as a cell that is not part of the layout.
            Some((cell, _)) if cell.starts_with("\"$$$CONTEXT_INFO$$$\"") => continue,
            Some((_, what)) if what.starts_with("Warning:") => continue,
            Some((cell, what)) if what.starts_with("Unknown layer/datatype") => {
                let cell = cell.split(" (byte").next().unwrap_or(cell);
                (
                    &mut found.notes,
                    format!("Magic skipped shapes in {cell}: {what}"),
                )
            }
            _ => (&mut found.problems, format!("Magic: {line}")),
        };
        if list.len() < 20 && !list.contains(&text) {
            list.push(text);
        }
    }
    found
}

/// The log from where our script starts. Before that comes the PDK's start-up file, which may complain
/// about optional extras of the machine it was packed on.
fn script_log(log: &str) -> &str {
    log.find("Loading \"run.tcl\"")
        .and_then(|i| log.get(i..))
        .unwrap_or(log)
}
