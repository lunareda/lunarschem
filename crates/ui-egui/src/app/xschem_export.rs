// SPDX-License-Identifier: GPL-3.0-or-later
//! "Export for xschem...": the whole design as a folder of `.sch` and `.sym` files.

use serde_json::{Value, json};

use crate::app::FerroSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::components::toast::Severity;

/// A design in xschem's format, ready for the host to write (`doc.export_xschem`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XschemExport {
    /// The design's name, without extension.
    pub name: String,
    /// The file to open in xschem.
    pub top: String,
    /// File names and texts; no name has a folder in it.
    pub files: Vec<(String, String)>,
    pub notes: Vec<String>,
}

impl XschemExport {
    fn from_result(value: &Value) -> Option<Self> {
        let text = |v: &Value, key: &str| v.get(key)?.as_str().map(str::to_owned);
        Some(Self {
            name: text(value, "name")?,
            top: text(value, "top")?,
            files: value
                .get("files")?
                .as_array()?
                .iter()
                .map(|f| Some((text(f, "name")?, text(f, "text")?)))
                .collect::<Option<_>>()?,
            notes: value
                .get("notes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|n| n.as_str().map(str::to_owned))
                .collect(),
        })
    }

    /// The name of the folder that holds the files.
    #[must_use]
    pub fn folder(&self) -> String {
        format!("{}_xschem", self.name)
    }

    /// The folder as a zip, for a host that can only hand over one file.
    ///
    /// # Errors
    /// Returns a message when the design is too large for one zip.
    pub fn zip(&self) -> Result<Vec<u8>, String> {
        let folder = self.folder();
        let files: Vec<(String, &[u8])> = self
            .files
            .iter()
            .map(|(name, text)| (format!("{folder}/{name}"), text.as_bytes()))
            .collect();
        ferroschem_sim::extmodel::write_zip(&files).map_err(|e| e.to_string())
    }
}

impl FerroSchemUi {
    /// Make the xschem files of the design and ask the host where they go
    /// ([`PlatformRequest::ExportXschem`]).
    pub fn request_export_xschem(&mut self) {
        match self.session.execute("doc.export_xschem", &json!({})) {
            Ok(value) => match XschemExport::from_result(&value) {
                Some(export) => self
                    .platform_requests
                    .push(PlatformRequest::ExportXschem(export)),
                None => self.report_error("doc.export_xschem returned no files"),
            },
            Err(err) => self.report_error(err.to_string()),
        }
    }

    /// Say where the files went (`place`), what to open and what xschem still needs.
    pub fn finish_xschem_export(&mut self, export: &XschemExport, place: &str) {
        let mut text = format!("Exported to {place}. Open {} in xschem.", export.top);
        for note in &export.notes {
            text.push('\n');
            text.push_str(note);
        }
        let severity = if export.notes.is_empty() {
            Severity::Success
        } else {
            Severity::Warning
        };
        self.toasts.push(severity, text);
    }
}
