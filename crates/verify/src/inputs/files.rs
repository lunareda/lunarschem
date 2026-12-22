// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading a layout file, and for Magic every cell file it needs.

use std::sync::Arc;

use ferrolayout::{Layout, MAX_GDS_BYTES, load_mag, parse_gds, parse_mag};

use crate::{Pdk, ToolHost, ToolRequest, VerifyError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutFormat {
    Gds,
    Mag,
}

/// A layout file on disk, split into the parts the tools ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutSource {
    pub path: String,
    pub dir: String,
    /// File name without its extension; for Magic this is also the cell's name.
    pub stem: String,
    pub format: LayoutFormat,
    /// GDSII to check in place of the file: the layout as it is on screen, not saved yet. `path` is
    /// then only its name.
    pub unsaved: Option<Arc<Vec<u8>>>,
}

fn is_gds_extension(ext: &str) -> bool {
    matches!(ext.to_ascii_lowercase().as_str(), "gds" | "gds2" | "gdsii")
}

impl LayoutSource {
    /// Whether the file is gzip-compressed (`.gds.gz`). The viewer reads it; the check tools are
    /// handed plain GDSII only.
    #[must_use]
    pub fn is_compressed(&self) -> bool {
        self.unsaved.is_none() && self.path.to_ascii_lowercase().ends_with(".gz")
    }

    /// A layout that differs from its file or has none; `gds` is what it holds now.
    #[must_use]
    pub fn unsaved(name: &str, gds: Vec<u8>) -> Self {
        Self {
            path: name.to_owned(),
            dir: String::new(),
            stem: name.to_owned(),
            format: LayoutFormat::Gds,
            unsaved: Some(Arc::new(gds)),
        }
    }

    /// Put the layout into the run's folder: `design.gds`, or for Magic's own files the folder
    /// `design`.
    pub(crate) fn hand_to(&self, request: &mut ToolRequest) {
        let file = "design.gds".to_owned();
        match (&self.unsaved, self.format) {
            (Some(gds), _) => request.files.push((file, gds.to_vec())),
            (None, LayoutFormat::Gds) => request.links.push((file, self.path.clone())),
            (None, LayoutFormat::Mag) => {
                request.links.push(("design".to_owned(), self.dir.clone()));
            }
        }
    }

    /// Refuse a compressed layout before a check tool is started on it.
    ///
    /// # Errors
    /// For a `.gds.gz` file.
    pub fn require_uncompressed(&self) -> Result<(), VerifyError> {
        if self.is_compressed() {
            return Err(VerifyError::Invalid(
                "not supported yet: checks on a gzip-compressed layout; unpack it to .gds first"
                    .to_owned(),
            ));
        }
        Ok(())
    }
    /// # Errors
    /// When the file does not exist or is neither GDSII nor `.mag`.
    pub fn find(host: &dyn ToolHost, path: &str) -> Result<Self, VerifyError> {
        let full = host.resolve(path).ok_or_else(|| VerifyError::File {
            path: path.to_owned(),
            reason: "no such file".to_owned(),
        })?;
        let full = full.replace('\\', "/");
        let (dir, file) = full.rsplit_once('/').unwrap_or((".", &full));
        // `chip.gds.gz` is a gzip-compressed GDSII file whose cell-file stem is `chip`.
        let unzipped = file
            .strip_suffix(".gz")
            .or_else(|| file.strip_suffix(".GZ"))
            .filter(|f| is_gds_extension(f.rsplit_once('.').map_or("", |(_, e)| e)));
        let (stem, ext) = unzipped
            .unwrap_or(file)
            .rsplit_once('.')
            .unwrap_or((file, ""));
        let format = match ext.to_ascii_lowercase().as_str() {
            e if is_gds_extension(e) => LayoutFormat::Gds,
            "mag" => LayoutFormat::Mag,
            other => {
                return Err(VerifyError::Invalid(format!(
                    "not supported yet: layout file type `.{other}` (use .gds, .gds.gz or .mag)"
                )));
            }
        };
        Ok(Self {
            dir: dir.to_owned(),
            stem: stem.to_owned(),
            format,
            path: full,
            unsaved: None,
        })
    }
}

/// Read a layout with everything it refers to.
///
/// # Errors
/// When the file is missing or broken.
pub fn load_layout(
    host: &dyn ToolHost,
    source: &LayoutSource,
    pdk: Option<&Pdk>,
) -> Result<Layout, VerifyError> {
    if source.format == LayoutFormat::Gds {
        return Ok(parse_gds(&host.read_file(&source.path, MAX_GDS_BYTES)?)?);
    }
    let read = |path: &str| {
        host.read_file(path, ferrolayout::mag::MAX_MAG_BYTES)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
    };
    // Read the top file on its own first, so that a missing or unreadable file gets its real reason.
    let top = read(&source.path)?;
    let tech = parse_mag(&top)?.tech;
    if let Some(pdk) = pdk
        && !tech.is_empty()
        && tech != pdk.tech
    {
        return Err(VerifyError::Invalid(format!(
            "the layout is drawn for `{tech}`, not for PDK `{}`",
            pdk.name
        )));
    }
    let lambda = pdk.map_or(
        if tech.starts_with("gf180") {
            0.05
        } else {
            0.01
        },
        |p| p.lambda_um,
    );
    let mut fetch = |cell: &str, hint: Option<&str>| {
        if cell == source.stem {
            return Some(top.clone());
        }
        // A cell name becomes part of a path here, so it must not climb out of the folder.
        if cell.contains(['/', '\\']) {
            return None;
        }
        let hinted = hint.map(|h| folder(h, source, pdk));
        hinted
            .iter()
            .chain(std::iter::once(&source.dir))
            .chain(pdk.map(|p| p.mag_dirs.as_slice()).unwrap_or_default())
            .find_map(|dir| read(&host.resolve(&format!("{dir}/{cell}.mag"))?).ok())
    };
    Ok(load_mag(&source.stem, lambda, &mut fetch)?)
}

/// A folder named in a `use` line: absolute, relative to the design, or starting at the PDK.
fn folder(hint: &str, source: &LayoutSource, pdk: Option<&Pdk>) -> String {
    if let Some(rest) = hint.strip_prefix("$PDKPATH")
        && let Some(pdk) = pdk
    {
        return format!("{}/{}{rest}", pdk.root, pdk.name);
    }
    if hint.starts_with('/') {
        hint.to_owned()
    } else {
        format!("{}/{hint}", source.dir)
    }
}
