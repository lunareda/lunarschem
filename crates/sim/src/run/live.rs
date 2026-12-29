// SPDX-License-Identifier: GPL-3.0-or-later
//! What ngspice has written so far: a `.raw` file that is still growing.
//!
//! ngspice writes each point as it computes it and puts the point count into the header only when
//! an analysis ends. [`preview`] takes the complete rows there are and states their number.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Longest header this reads.
const MAX_HEADER: usize = 1024 * 1024;

/// The analysis that is running, as a `.raw` file of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivePreview {
    pub raw: Vec<u8>,
    /// Points computed so far.
    pub points: usize,
    /// One point in `every` is in `raw`, and always the newest.
    pub every: usize,
    /// The run was stopped or reached its time limit, and this is all it computed.
    pub last: bool,
}

/// The newest analysis in the file at `path`, at most about `max_bytes` of its rows. `None` until
/// there is a complete row, or when the file is not a binary `.raw` file.
#[must_use]
pub fn preview(path: &Path, max_bytes: usize) -> Option<LivePreview> {
    preview_unless(path, max_bytes, &|| false)
}

/// Bytes read at once when only some of the rows are wanted.
const BLOCK: usize = 1024 * 1024;
/// Rows further apart than this are read one by one: finding a row takes about as long as reading
/// this many bytes.
const FAR_APART: usize = 4096;

/// As [`preview`], and `None` as soon as `ended` says that nobody waits for it any more.
pub(crate) fn preview_unless(
    path: &Path,
    max_bytes: usize,
    ended: &dyn Fn() -> bool,
) -> Option<LivePreview> {
    let mut file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let mut at = 0u64;
    loop {
        let (header, data) = read_header(&mut file, at)?;
        let count = |key: &str| -> Option<usize> {
            let line = header.lines().find(|l| l.starts_with(key))?;
            line[key.len()..].trim().parse().ok()
        };
        let variables = count("No. Variables:")?;
        let complex = header
            .lines()
            .any(|l| l.starts_with("Flags:") && l.contains("complex"));
        let row = variables.checked_mul(if complex { 16 } else { 8 })?;
        if row == 0 {
            return None;
        }
        // Zero while the analysis runs; a finished one is followed by the next.
        let stated = count("No. Points:").unwrap_or(0) as u64;
        let end = data.checked_add(stated.checked_mul(row as u64)?)?;
        if stated > 0 && end < length {
            at = end;
            // The next header may still be half written; then show this analysis.
            if read_header(&mut file, at).is_some() {
                continue;
            }
        }
        let available = usize::try_from((length.checked_sub(data)?) / row as u64).ok()?;
        let points = if stated > 0 {
            available.min(usize::try_from(stated).ok()?)
        } else {
            available
        };
        if points == 0 {
            return None;
        }
        let every = points.div_ceil((max_bytes / row).max(2)).max(1);
        let mut rows: Vec<usize> = (0..points).step_by(every).collect();
        if rows.last() != Some(&(points - 1)) {
            rows.push(points - 1);
        }
        let mut raw = Vec::with_capacity(header.len() + rows.len() * row);
        for line in header.split_inclusive('\n') {
            if line.starts_with("No. Points:") {
                raw.extend_from_slice(format!("No. Points: {}\n", rows.len()).as_bytes());
            } else {
                raw.extend_from_slice(line.as_bytes());
            }
        }
        if every == 1 {
            file.seek(SeekFrom::Start(data)).ok()?;
            let start = raw.len();
            raw.resize(start + points * row, 0);
            file.read_exact(&mut raw[start..]).ok()?;
        } else if every * row <= FAR_APART {
            // Whole strides, so that the wanted row is always the first of its stride.
            let stride = every * row;
            let mut block = vec![0u8; (BLOCK / stride).max(1) * stride];
            let mut left = points * row;
            file.seek(SeekFrom::Start(data)).ok()?;
            while left > 0 {
                if ended() {
                    return None;
                }
                let size = left.min(block.len());
                let part = block.get_mut(..size)?;
                file.read_exact(part).ok()?;
                left -= part.len();
                for kept in part.chunks(stride) {
                    raw.extend_from_slice(kept.get(..row)?);
                }
                // The newest row, unless its stride begins with it.
                if left == 0 && !(points - 1).is_multiple_of(every) {
                    raw.extend_from_slice(part.get(part.len() - row..)?);
                }
            }
        } else {
            for (done, index) in rows.into_iter().enumerate() {
                if done % 1024 == 0 && ended() {
                    return None;
                }
                file.seek(SeekFrom::Start(data + (index * row) as u64))
                    .ok()?;
                let start = raw.len();
                raw.resize(start + row, 0);
                file.read_exact(&mut raw[start..]).ok()?;
            }
        }
        return Some(LivePreview {
            raw,
            points,
            every,
            last: false,
        });
    }
}

/// The header that starts at `at`, up to and with its `Binary:` line, and where the rows start.
fn read_header(file: &mut File, at: u64) -> Option<(String, u64)> {
    const END: &[u8] = b"Binary:\n";
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    while bytes.len() < MAX_HEADER {
        let read = file.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        bytes.extend_from_slice(&chunk[..read]);
        if let Some(found) = bytes.windows(END.len()).position(|w| w == END) {
            bytes.truncate(found + END.len());
            let data = at + bytes.len() as u64;
            return Some((String::from_utf8_lossy(&bytes).into_owned(), data));
        }
    }
    None
}
