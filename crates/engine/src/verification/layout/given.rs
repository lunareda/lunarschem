// SPDX-License-Identifier: GPL-3.0-or-later
//! Magic, DEF and LEF layouts handed over as data, with the files they refer to: a browser has no
//! folder to look for those in.

use std::collections::BTreeMap;

use lunarlayout::{Layout, parse_mag};
use lunarlayout_verify::{
    LayoutSource, PdkChoice, ToolHost, ToolOutput, ToolRequest, VerifyError, load_layout_with,
};

/// The folder the given files seem to be in.
const FOLDER: &str = "/layout";

/// Whether `name` is a layout that may need other files: Magic, DEF or LEF.
#[must_use]
pub fn is_text_layout(name: &str) -> bool {
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    ["mag", "def", "lef", "tlef"]
        .iter()
        .any(|known| ending.eq_ignore_ascii_case(known))
}

/// The cells the Magic file `text` places, each with the folder it names, if any. None for a broken
/// file, which gives its reason when it is loaded.
#[must_use]
pub fn placed_magic_cells(text: &str) -> Vec<(String, Option<String>)> {
    let uses = parse_mag(text).map(|cell| cell.uses).unwrap_or_default();
    uses.into_iter().map(|u| (u.cell, u.path)).collect()
}

/// Files in memory, all in [`FOLDER`].
#[derive(Debug)]
struct GivenFiles(BTreeMap<String, Vec<u8>>);

impl GivenFiles {
    fn get(&self, path: &str) -> Option<&Vec<u8>> {
        self.0.get(path.strip_prefix(FOLDER)?.strip_prefix('/')?)
    }
}

impl ToolHost for GivenFiles {
    fn read_file(&self, path: &str, max: usize) -> Result<Vec<u8>, VerifyError> {
        let bytes = self.get(path).ok_or_else(|| VerifyError::File {
            path: path.to_owned(),
            reason: "no such file".to_owned(),
        })?;
        if bytes.len() > max {
            return Err(VerifyError::LimitExceeded(format!("{path} is too large")));
        }
        Ok(bytes.clone())
    }

    fn resolve(&self, path: &str) -> Option<String> {
        self.get(path).map(|_| path.to_owned())
    }

    fn list_dir(&self, path: &str) -> Vec<String> {
        if path == FOLDER {
            self.0.keys().cloned().collect()
        } else {
            Vec::new()
        }
    }

    fn var(&self, _name: &str) -> Option<String> {
        None
    }

    fn run(&self, _request: &ToolRequest) -> Result<ToolOutput, VerifyError> {
        Err(VerifyError::ToolMissing("no layout tools here".to_owned()))
    }
}

/// Read the layout `name` from `bytes`; `beside` are the files next to it, by name.
pub(super) fn load(
    name: &str,
    bytes: Vec<u8>,
    beside: BTreeMap<String, Vec<u8>>,
) -> Result<Layout, VerifyError> {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let mut files = beside;
    files.insert(name.to_owned(), bytes);
    let host = GivenFiles(files);
    let source = LayoutSource::find(&host, &format!("{FOLDER}/{name}"))?;
    load_layout_with(&host, &source, PdkChoice::default())
}
