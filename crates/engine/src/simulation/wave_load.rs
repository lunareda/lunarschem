// SPDX-License-Identifier: GPL-3.0-or-later
//! `wave.load`: load a waveform file of any format LunarWave reads into the session's results.
//!
//! Three formats are read, each by its own LunarWave crate:
//! - SPICE `.raw`, the analogue results ngspice writes (`lunarwave-raw`, through `lunarschem-sim`);
//! - VCD, the text value change dump digital simulators write (`lunarwave-vcd`);
//! - FST, the compressed binary dump of open-source digital simulators (`lunarwave-fst`).
//!
//! The format comes from `format`, or else from the file name's extension, or else from the
//! first bytes of the file. A VCD or FST file gives one plot whose logic signals sit in digital
//! groups, one group per scope, which the viewer draws as lanes next to analogue traces.
//! `sim.load_raw` reads `.raw` data only and keeps its own parameters.

use lunarschem_sim::{MAX_RAW_BYTES, RawLoadOptions, SimError, parse_raw_bytes_with_options};
use lunarwave::WaveformDataset;
use serde_json::Value;

use crate::{EngineError, Session, base64, parse_bool_param};

/// Largest file `wave.load` reads, whatever its format: what a run's own results may be.
pub const MAX_WAVE_FILE_BYTES: usize = MAX_RAW_BYTES;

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
        } else if lunarwave_fst::looks_like_fst(head) {
            Some(Self::Fst)
        } else if lunarwave_vcd::looks_like_vcd(head) {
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

/// Whether a simulator's VCD or FST file lists no signals: a testbench without a signal is a testbench
/// all the same.
#[must_use]
pub fn is_empty_dump(bytes: &[u8]) -> bool {
    match WaveFormat::sniff(bytes) {
        Some(WaveFormat::Vcd) => !bytes.windows(4).any(|word| word == b"$var"),
        Some(WaveFormat::Fst) => !lists_fst_signals(bytes),
        Some(WaveFormat::Raw) | None => false,
    }
}

/// Whether one of the blocks of an FST file lists signals. A block is its kind in one byte, then its
/// length in eight, which counts those eight.
fn lists_fst_signals(bytes: &[u8]) -> bool {
    /// The list of signals.
    const GEOMETRY: u8 = 3;
    /// A whole file packed as one block, which only its reader can look into.
    const PACKED: u8 = 254;
    /// Room for values that were never written, with no length.
    const UNUSED: u8 = 255;
    let mut rest = bytes;
    while let Some((&kind, after)) = rest.split_first() {
        if kind == GEOMETRY || kind == PACKED {
            return true;
        }
        let length = after
            .first_chunk::<8>()
            .and_then(|length| usize::try_from(u64::from_be_bytes(*length)).ok())
            .filter(|length| *length >= 8);
        let Some(next) = length.and_then(|length| after.get(length..)) else {
            // Other than in the last block this is damage, and reading the file says which.
            return kind != UNUSED;
        };
        rest = next;
    }
    false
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
        WaveFormat::Vcd => lunarwave_vcd::parse_vcd_bytes(bytes)
            .map_err(|e| EngineError::WaveFile(format!("VCD: {e}")))?,
        WaveFormat::Fst => lunarwave_fst::parse_fst_bytes(bytes)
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
