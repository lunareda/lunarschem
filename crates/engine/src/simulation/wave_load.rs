// SPDX-License-Identifier: GPL-3.0-or-later
//! `wave.load`: load a waveform file of any format FerroSignal reads into the session's results.
//!
//! Three formats are read, each by its own FerroSignal crate:
//! - SPICE `.raw`, the analogue results ngspice writes (`ferrosignal-raw`, through `ferroschem-sim`);
//! - VCD, the text value change dump digital simulators write (`ferrosignal-vcd`);
//! - FST, the compressed binary dump of open-source digital simulators (`ferrosignal-fst`).
//!
//! The format comes from `format`, or else from the file name's extension, or else from the
//! first bytes of the file. A VCD or FST file gives one plot whose logic signals sit in digital
//! groups, one group per scope, which the viewer draws as lanes next to analogue traces.
//! `sim.load_raw` reads `.raw` data only and keeps its own parameters.

use ferroschem_sim::{MAX_RAW_BYTES, RawLoadOptions, SimError, parse_raw_bytes_with_options};
use ferrosignal::WaveformDataset;
use serde_json::Value;

use crate::{EngineError, Session, base64, parse_bool_param};

/// Largest file `wave.load` reads, whatever its format: 512 MiB, or 64 MiB in a browser.
pub const MAX_WAVE_FILE_BYTES: usize = if cfg!(target_arch = "wasm32") {
    64 * 1024 * 1024
} else {
    512 * 1024 * 1024
};

/// A waveform file format `wave.load` reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaveFormat {
    /// SPICE `.raw` (ASCII or binary).
    Raw,
    /// Value change dump text.
    Vcd,
    /// Fast signal trace binary.
    Fst,
}

impl WaveFormat {
    /// The format named by a `format` parameter (`raw`, `vcd`, `fst`); `None` for `auto`.
    fn from_param(name: &str) -> Result<Option<Self>, EngineError> {
        match name.trim().to_ascii_lowercase().as_str() {
            "auto" | "" => Ok(None),
            "raw" => Ok(Some(Self::Raw)),
            "vcd" => Ok(Some(Self::Vcd)),
            "fst" => Ok(Some(Self::Fst)),
            other => Err(EngineError::InvalidParams(format!(
                "unknown `format` `{other}` (expected auto, raw, vcd or fst)"
            ))),
        }
    }

    /// The format a file name's extension names, if any.
    #[must_use]
    pub fn from_file_name(name: &str) -> Option<Self> {
        let ext = name.rsplit_once('.').map(|(_, ext)| ext)?;
        match ext.to_ascii_lowercase().as_str() {
            "raw" => Some(Self::Raw),
            "vcd" => Some(Self::Vcd),
            "fst" => Some(Self::Fst),
            _ => None,
        }
    }

    /// The format the first bytes of a file point to: SPICE `.raw` starts with a `Title:` or
    /// `Plotname:` line; FST and VCD are recognised by their own readers. `None` when nothing
    /// matches.
    #[must_use]
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        let head = bytes.get(..bytes.len().min(256)).unwrap_or_default();
        let text = String::from_utf8_lossy(head);
        let first = text.trim_start();
        if first.starts_with("Title:") || first.starts_with("Plotname:") {
            Some(Self::Raw)
        } else if ferrosignal_fst::looks_like_fst(head) {
            Some(Self::Fst)
        } else if ferrosignal_vcd::looks_like_vcd(head) {
            Some(Self::Vcd)
        } else {
            None
        }
    }

    /// The name of the format, as `wave.load` reports it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Vcd => "vcd",
            Self::Fst => "fst",
        }
    }
}

/// Read `bytes` as `format` into a dataset. `corner` labels every plot read; `raw_opts` applies
/// to `.raw` data only.
pub fn read_wave_bytes(
    bytes: &[u8],
    format: WaveFormat,
    raw_opts: &RawLoadOptions,
    corner: Option<&str>,
) -> Result<WaveformDataset, EngineError> {
    if bytes.len() > MAX_WAVE_FILE_BYTES {
        return Err(SimError::LimitExceeded("waveform file exceeds MAX_WAVE_FILE_BYTES").into());
    }
    let mut dataset = match format {
        WaveFormat::Raw => return Ok(parse_raw_bytes_with_options(bytes, raw_opts)?),
        WaveFormat::Vcd => ferrosignal_vcd::parse_vcd_bytes(bytes)
            .map_err(|e| EngineError::WaveFile(format!("VCD: {e}")))?,
        WaveFormat::Fst => ferrosignal_fst::parse_fst_bytes(bytes)
            .map_err(|e| EngineError::WaveFile(format!("FST: {e}")))?,
    };
    if let Some(label) = corner {
        for plot in &mut dataset.plots {
            plot.corner = Some(label.to_owned());
        }
    }
    Ok(dataset)
}

impl Session {
    /// `wave.load`: read waveform data from `bytes_base64`, `text` or (outside a browser)
    /// `path`, in the format `format` names or that the file shows, and show it as the
    /// session's results (`append` adds its plots to the ones already loaded).
    pub(crate) fn cmd_wave_load(&mut self, params: &Value) -> Result<Value, EngineError> {
        let append = parse_bool_param(params, "append", false)?;
        let corner = optional_label(params, "corner")?;
        let name = optional_label(params, "name")?;
        let (bytes, source_name) = wave_bytes(params, name)?;
        let requested =
            match params.get("format") {
                None | Some(Value::Null) => None,
                Some(v) => WaveFormat::from_param(v.as_str().ok_or_else(|| {
                    EngineError::InvalidParams("`format` must be a string".into())
                })?)?,
            };
        let format = requested
            .or_else(|| source_name.as_deref().and_then(WaveFormat::from_file_name))
            .or_else(|| WaveFormat::sniff(&bytes))
            .ok_or_else(|| {
                EngineError::InvalidParams(
                    "cannot tell the waveform format: give `format` (raw, vcd or fst) or a file name ending in .raw, .vcd or .fst".into(),
                )
            })?;
        let raw_opts = RawLoadOptions {
            corner_label: corner.clone(),
            max_bytes: MAX_RAW_BYTES as u64,
            ..RawLoadOptions::default()
        };
        let dataset = read_wave_bytes(&bytes, format, &raw_opts, corner.as_deref())?;
        let log = params
            .get("log")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .or_else(|| source_name.map(|n| format!("Loaded {n}")));
        // Only `.raw` bytes can be exported again as `.raw`.
        let keep = (format == WaveFormat::Raw && !append).then_some(bytes);
        let mut summary = self.install_loaded_dataset(dataset, append, keep, log)?;
        if let Some(obj) = summary.as_object_mut() {
            obj.insert("format".to_owned(), Value::from(format.as_str()));
        }
        Ok(summary)
    }
}

fn optional_label(params: &Value, key: &str) -> Result<Option<String>, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| {
                EngineError::InvalidParams(format!("`{key}` must be a non-empty string"))
            }),
    }
}

/// The file's bytes and the name used to tell its format.
fn wave_bytes(
    params: &Value,
    name: Option<String>,
) -> Result<(Vec<u8>, Option<String>), EngineError> {
    if let Some(b64) = params.get("bytes_base64").and_then(Value::as_str) {
        if b64.len() > MAX_WAVE_FILE_BYTES.saturating_mul(2) {
            return Err(SimError::LimitExceeded("waveform base64 input exceeds cap").into());
        }
        let bytes = base64::decode(b64)
            .map_err(|e| EngineError::InvalidParams(format!("invalid `bytes_base64`: {e}")))?;
        return Ok((bytes, name));
    }
    if let Some(text) = params.get("text").and_then(Value::as_str) {
        return Ok((text.as_bytes().to_vec(), name));
    }
    if let Some(path) = params.get("path").and_then(Value::as_str) {
        let bytes = read_wave_path(path)?;
        let name = name.or_else(|| Some(path.to_owned()));
        return Ok((bytes, name));
    }
    Err(EngineError::InvalidParams(
        "expected `bytes_base64`, `text` or `path`".into(),
    ))
}

#[cfg(not(target_arch = "wasm32"))]
fn read_wave_path(path: &str) -> Result<Vec<u8>, EngineError> {
    use std::io::Read as _;

    let file = std::fs::File::open(path)
        .map_err(|e| EngineError::WaveFile(format!("cannot open {path}: {e}")))?;
    let mut buf = Vec::new();
    file.take(MAX_WAVE_FILE_BYTES.saturating_add(1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| EngineError::WaveFile(format!("cannot read {path}: {e}")))?;
    if buf.len() > MAX_WAVE_FILE_BYTES {
        return Err(SimError::LimitExceeded("waveform file exceeds MAX_WAVE_FILE_BYTES").into());
    }
    Ok(buf)
}

#[cfg(target_arch = "wasm32")]
fn read_wave_path(_path: &str) -> Result<Vec<u8>, EngineError> {
    Err(EngineError::InvalidParams(
        "not supported yet: `path` in a browser; pass `bytes_base64`".into(),
    ))
}
