// SPDX-License-Identifier: GPL-3.0-or-later
//! `.raw` waveform reading for simulation runs.
//!
//! The reader itself is FerroSignal's `ferrosignal-raw` crate. This module keeps the
//! simulation crate's names and turns the reader's errors into [`SimError`], so a damaged
//! file reaches the engine the same way it always has.

use std::io::BufRead;

use ferrosignal::WaveformDataset;
pub use ferrosignal_raw::{
    DEFAULT_DOWNSAMPLE_MAX_POINTS, MAX_RAW_BYTES, MAX_STREAM_RAW_BYTES, MAX_STREAM_SOURCE_POINTS,
    RawError, RawLoadOptions, RawPlotHeaderSummary,
};

use crate::SimError;

impl From<RawError> for SimError {
    fn from(err: RawError) -> Self {
        match err {
            RawError::Parse(msg) => Self::RawParse(msg),
            RawError::LimitExceeded(what) => Self::LimitExceeded(what),
            RawError::Waveform(err) => Self::Waveform(err),
        }
    }
}

/// Parse a Binary or ASCII `.raw` byte buffer into a [`WaveformDataset`].
pub fn parse_raw_bytes(bytes: &[u8]) -> Result<WaveformDataset, SimError> {
    Ok(ferrosignal_raw::parse_raw_bytes(bytes)?)
}

/// Parse a Binary or ASCII `.raw` byte buffer using explicit [`RawLoadOptions`].
pub fn parse_raw_bytes_with_options(
    bytes: &[u8],
    opts: &RawLoadOptions,
) -> Result<WaveformDataset, SimError> {
    Ok(ferrosignal_raw::parse_raw_bytes_with_options(bytes, opts)?)
}

/// Parse a `.raw` stream with optional signal filtering and min-max downsampling.
pub fn parse_raw_reader<R: BufRead>(
    reader: R,
    opts: &RawLoadOptions,
) -> Result<WaveformDataset, SimError> {
    Ok(ferrosignal_raw::parse_raw_reader(reader, opts)?)
}

/// Read the headers and variable lists of a `.raw` stream without its samples.
pub fn inspect_raw_reader<R: BufRead>(
    reader: R,
    max_bytes: u64,
) -> Result<Vec<RawPlotHeaderSummary>, SimError> {
    Ok(ferrosignal_raw::inspect_raw_reader(reader, max_bytes)?)
}

/// Stream a `.raw` file from disk with [`RawLoadOptions`].
#[cfg(not(target_arch = "wasm32"))]
pub fn parse_raw_file(
    path: &std::path::Path,
    opts: &RawLoadOptions,
) -> Result<WaveformDataset, SimError> {
    Ok(ferrosignal_raw::parse_raw_file(path, opts)?)
}
