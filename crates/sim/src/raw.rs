// SPDX-License-Identifier: GPL-3.0-or-later
//! Hostile-input-safe `ngspice` Binary and ASCII `.raw` parser.
//!
//! Supports concatenated multi-plot `.raw` files (e.g. `.ac` + `.op` + `.tran`),
//! real and complex vectors, `grid=3` logarithmic frequency hints, and strict
//! pre-allocation size caps.

use ferroschem_waveform::{
    Complex64, MAX_PLOTS_PER_DATASET, MAX_POINTS_PER_SIGNAL, MAX_SIGNALS_PER_PLOT, Plot, ScaleMode,
    Signal, SignalKind, WaveformDataset,
};

use crate::SimError;

/// Maximum `.raw` byte buffer accepted by [`parse_raw_bytes`] (64 MiB).
pub const MAX_RAW_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RawPayloadKind {
    Binary,
    Ascii,
}

#[derive(Debug, Clone)]
struct RawVarMeta {
    name: String,
    kind: SignalKind,
    log_hint: bool,
}

#[derive(Debug)]
struct RawPlotHeader {
    title: String,
    date: String,
    plot_name: String,
    is_complex: bool,
    nvars: usize,
    npts: usize,
    vars: Vec<RawVarMeta>,
    payload: RawPayloadKind,
}

/// Parse an `ngspice` Binary or ASCII `.raw` byte buffer into a [`WaveformDataset`].
pub fn parse_raw_bytes(bytes: &[u8]) -> Result<WaveformDataset, SimError> {
    if bytes.is_empty() {
        return Err(SimError::RawParse("empty .raw buffer".to_owned()));
    }
    if bytes.len() > MAX_RAW_BYTES {
        return Err(SimError::LimitExceeded(
            ".raw payload exceeds MAX_RAW_BYTES",
        ));
    }

    let mut dataset = WaveformDataset::new();
    let mut pos = 0_usize;

    while pos < bytes.len() {
        // Skip blank whitespace/newlines between concatenated plots.
        while let Some(&b) = bytes.get(pos) {
            if b == b'\n' || b == b'\r' || b == b' ' || b == b'\t' {
                pos += 1;
            } else {
                break;
            }
        }
        if pos >= bytes.len() {
            break;
        }
        if dataset.plots.len() >= MAX_PLOTS_PER_DATASET {
            return Err(SimError::LimitExceeded(
                "plot count exceeds MAX_PLOTS_PER_DATASET",
            ));
        }

        let (header, next_pos) = parse_header(bytes, pos)?;
        pos = next_pos;

        let plot = match header.payload {
            RawPayloadKind::Binary => {
                let (plot, after) = parse_binary_payload(&header, bytes, pos)?;
                pos = after;
                plot
            }
            RawPayloadKind::Ascii => {
                let (plot, after) = parse_ascii_payload(&header, bytes, pos)?;
                pos = after;
                plot
            }
        };
        dataset.push_plot(plot)?;
    }

    if dataset.plots.is_empty() {
        return Err(SimError::RawParse("no plots found in .raw data".to_owned()));
    }
    Ok(dataset)
}

fn read_line_bytes(bytes: &[u8], pos: usize) -> Option<(&[u8], usize)> {
    if pos >= bytes.len() {
        return None;
    }
    let slice = bytes.get(pos..)?;
    match slice.iter().position(|&b| b == b'\n') {
        Some(rel_end) => {
            let mut line = slice.get(..rel_end)?;
            if line.ends_with(b"\r") {
                line = line.get(..line.len().saturating_sub(1))?;
            }
            Some((line, pos + rel_end + 1))
        }
        None => {
            let mut line = slice;
            if line.ends_with(b"\r") {
                line = line.get(..line.len().saturating_sub(1))?;
            }
            Some((line, bytes.len()))
        }
    }
}

fn parse_header(bytes: &[u8], start: usize) -> Result<(RawPlotHeader, usize), SimError> {
    let mut pos = start;
    let mut title = String::new();
    let mut date = String::new();
    let mut plot_name = String::new();
    let mut is_complex = false;
    let mut nvars: Option<usize> = None;
    let mut npts: Option<usize> = None;
    let mut vars: Vec<RawVarMeta> = Vec::new();
    let mut in_variables = false;

    while let Some((raw_line, next_pos)) = read_line_bytes(bytes, pos) {
        pos = next_pos;
        let line = std::str::from_utf8(raw_line)
            .map_err(|_| SimError::RawParse("non-UTF8 bytes in .raw header".to_owned()))?;
        let trimmed = line.trim();

        if trimmed.eq_ignore_ascii_case("Binary:") || trimmed.eq_ignore_ascii_case("Values:") {
            let payload = if trimmed.eq_ignore_ascii_case("Binary:") {
                RawPayloadKind::Binary
            } else {
                RawPayloadKind::Ascii
            };
            let nvars_val = nvars.ok_or_else(|| {
                SimError::RawParse("missing `No. Variables:` header in .raw".to_owned())
            })?;
            let npts_val = npts.ok_or_else(|| {
                SimError::RawParse("missing `No. Points:` header in .raw".to_owned())
            })?;
            if nvars_val == 0 {
                return Err(SimError::RawParse(
                    "plot must declare at least 1 variable".to_owned(),
                ));
            }
            if nvars_val > MAX_SIGNALS_PER_PLOT {
                return Err(SimError::LimitExceeded(
                    ".raw variable count exceeds MAX_SIGNALS_PER_PLOT",
                ));
            }
            if npts_val > MAX_POINTS_PER_SIGNAL {
                return Err(SimError::LimitExceeded(
                    ".raw point count exceeds MAX_POINTS_PER_SIGNAL",
                ));
            }
            if vars.len() != nvars_val {
                return Err(SimError::RawParse(format!(
                    "declared {nvars_val} variables, but parsed {} entries",
                    vars.len()
                )));
            }
            return Ok((
                RawPlotHeader {
                    title,
                    date,
                    plot_name,
                    is_complex,
                    nvars: nvars_val,
                    npts: npts_val,
                    vars,
                    payload,
                },
                pos,
            ));
        }

        if in_variables {
            if trimmed.is_empty() {
                continue;
            }
            // Some writers omit `Variables:` separation only if a known header appears unexpectedly.
            if let Some(meta) = parse_variable_line(trimmed, vars.len())? {
                if vars.len() >= MAX_SIGNALS_PER_PLOT {
                    return Err(SimError::LimitExceeded(
                        ".raw variable count exceeds MAX_SIGNALS_PER_PLOT",
                    ));
                }
                vars.push(meta);
                continue;
            }
        }

        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = strip_prefix_ci(trimmed, "Title:") {
            title = rest.trim().to_owned();
        } else if let Some(rest) = strip_prefix_ci(trimmed, "Date:") {
            date = rest.trim().to_owned();
        } else if let Some(rest) = strip_prefix_ci(trimmed, "Plotname:") {
            plot_name = rest.trim().to_owned();
        } else if let Some(rest) = strip_prefix_ci(trimmed, "Flags:") {
            for tok in rest.split_ascii_whitespace() {
                if tok.eq_ignore_ascii_case("complex") {
                    is_complex = true;
                }
            }
        } else if let Some(rest) = strip_prefix_ci(trimmed, "No. Variables:") {
            let parsed = rest
                .trim()
                .parse::<usize>()
                .map_err(|_| SimError::RawParse(format!("invalid No. Variables `{rest}`")))?;
            nvars = Some(parsed);
        } else if let Some(rest) = strip_prefix_ci(trimmed, "No. Points:") {
            let parsed = rest
                .trim()
                .parse::<usize>()
                .map_err(|_| SimError::RawParse(format!("invalid No. Points `{rest}`")))?;
            npts = Some(parsed);
        } else if strip_prefix_ci(trimmed, "Variables:").is_some() {
            in_variables = true;
        }
        // Ignore optional metadata lines such as Command:, Offset:, Dimensions:, Backannotation:.
    }

    Err(SimError::RawParse(
        "unexpected EOF before `Binary:` or `Values:` marker".to_owned(),
    ))
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        s.get(prefix.len()..)
    } else {
        None
    }
}

fn parse_variable_line(trimmed: &str, expected_idx: usize) -> Result<Option<RawVarMeta>, SimError> {
    let mut parts = trimmed.split_ascii_whitespace();
    let Some(idx_str) = parts.next() else {
        return Ok(None);
    };
    let idx = idx_str
        .parse::<usize>()
        .map_err(|_| SimError::RawParse(format!("invalid variable index `{idx_str}`")))?;
    if idx != expected_idx {
        return Err(SimError::RawParse(format!(
            "expected variable index {expected_idx}, found {idx}"
        )));
    }
    let name = parts
        .next()
        .ok_or_else(|| SimError::RawParse(format!("missing variable name on line `{trimmed}`")))?
        .to_owned();
    let type_str = parts.next().unwrap_or("generic");
    let kind = SignalKind::from_spice_type(type_str);
    let log_hint = parts.any(|tok| tok.eq_ignore_ascii_case("grid=3"));
    Ok(Some(RawVarMeta {
        name,
        kind,
        log_hint,
    }))
}

fn parse_binary_payload(
    header: &RawPlotHeader,
    bytes: &[u8],
    start: usize,
) -> Result<(Plot, usize), SimError> {
    let stride = if header.is_complex { 16_usize } else { 8_usize };
    let total_samples = header
        .nvars
        .checked_mul(header.npts)
        .ok_or(SimError::LimitExceeded("binary sample count overflow"))?;
    let payload_bytes = total_samples
        .checked_mul(stride)
        .ok_or(SimError::LimitExceeded("binary byte size overflow"))?;

    let end = start
        .checked_add(payload_bytes)
        .ok_or(SimError::LimitExceeded("binary end offset overflow"))?;
    let payload = bytes
        .get(start..end)
        .ok_or_else(|| SimError::RawParse("truncated Binary payload in .raw file".to_owned()))?;

    let mut signals = if header.is_complex {
        build_complex_signals_binary(header, payload)?
    } else {
        build_real_signals_binary(header, payload)?
    };

    // Ensure signals list is non-empty and matches metadata.
    for (sig, meta) in signals.iter_mut().zip(header.vars.iter()) {
        sig.name = meta.name.clone();
        sig.kind = meta.kind;
        sig.unit = meta.kind.default_unit().to_owned();
    }

    Ok((build_plot(header, signals), end))
}

fn build_real_signals_binary(
    header: &RawPlotHeader,
    payload: &[u8],
) -> Result<Vec<Signal>, SimError> {
    let mut columns: Vec<Vec<f64>> = (0..header.nvars)
        .map(|_| Vec::with_capacity(header.npts))
        .collect();
    let mut offset = 0_usize;
    for _pt in 0..header.npts {
        for col in &mut columns {
            let chunk = payload
                .get(offset..offset + 8)
                .ok_or_else(|| SimError::RawParse("truncated f64 sample".to_owned()))?;
            let arr: [u8; 8] = chunk
                .try_into()
                .map_err(|_| SimError::RawParse("invalid f64 slice".to_owned()))?;
            col.push(f64::from_le_bytes(arr));
            offset += 8;
        }
    }
    Ok(header
        .vars
        .iter()
        .zip(columns)
        .map(|(meta, data)| Signal::new_real(meta.name.clone(), meta.kind, data))
        .collect())
}

fn build_complex_signals_binary(
    header: &RawPlotHeader,
    payload: &[u8],
) -> Result<Vec<Signal>, SimError> {
    let mut columns: Vec<Vec<Complex64>> = (0..header.nvars)
        .map(|_| Vec::with_capacity(header.npts))
        .collect();
    let mut offset = 0_usize;
    for _pt in 0..header.npts {
        for col in &mut columns {
            let chunk = payload
                .get(offset..offset + 16)
                .ok_or_else(|| SimError::RawParse("truncated complex sample".to_owned()))?;
            let re_bytes: [u8; 8] = chunk
                .get(0..8)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| SimError::RawParse("invalid complex re slice".to_owned()))?;
            let im_bytes: [u8; 8] = chunk
                .get(8..16)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| SimError::RawParse("invalid complex im slice".to_owned()))?;
            col.push(Complex64::new(
                f64::from_le_bytes(re_bytes),
                f64::from_le_bytes(im_bytes),
            ));
            offset += 16;
        }
    }
    Ok(header
        .vars
        .iter()
        .zip(columns)
        .map(|(meta, data)| Signal::new_complex(meta.name.clone(), meta.kind, data))
        .collect())
}

fn parse_ascii_payload(
    header: &RawPlotHeader,
    bytes: &[u8],
    start: usize,
) -> Result<(Plot, usize), SimError> {
    let mut pos = start;
    let mut real_cols: Vec<Vec<f64>> = if header.is_complex {
        Vec::new()
    } else {
        (0..header.nvars)
            .map(|_| Vec::with_capacity(header.npts))
            .collect()
    };
    let mut cplx_cols: Vec<Vec<Complex64>> = if header.is_complex {
        (0..header.nvars)
            .map(|_| Vec::with_capacity(header.npts))
            .collect()
    } else {
        Vec::new()
    };

    for pt in 0..header.npts {
        let (first_line, next_pos) =
            read_next_nonempty_ascii_line(bytes, pos)?.ok_or_else(|| {
                SimError::RawParse(format!(
                    "unexpected EOF in ASCII Values section at point {pt}"
                ))
            })?;
        pos = next_pos;

        let mut parts = first_line.split_ascii_whitespace();
        let idx_tok = parts
            .next()
            .ok_or_else(|| SimError::RawParse("missing point index in Values".to_owned()))?;
        let parsed_pt = idx_tok
            .parse::<usize>()
            .map_err(|_| SimError::RawParse(format!("invalid ASCII point index `{idx_tok}`")))?;
        if parsed_pt != pt {
            return Err(SimError::RawParse(format!(
                "expected ASCII point index {pt}, found {parsed_pt}"
            )));
        }
        let val0_tok = parts
            .next()
            .ok_or_else(|| SimError::RawParse(format!("missing variable 0 value at point {pt}")))?;
        push_ascii_sample(
            header.is_complex,
            val0_tok,
            0,
            &mut real_cols,
            &mut cplx_cols,
        )?;

        for var_idx in 1..header.nvars {
            let (val_line, next_p) =
                read_next_nonempty_ascii_line(bytes, pos)?.ok_or_else(|| {
                    SimError::RawParse(format!(
                        "unexpected EOF reading variable {var_idx} at point {pt}"
                    ))
                })?;
            pos = next_p;
            let tok = val_line
                .split_ascii_whitespace()
                .next()
                .ok_or_else(|| SimError::RawParse("empty ASCII sample line".to_owned()))?;
            push_ascii_sample(
                header.is_complex,
                tok,
                var_idx,
                &mut real_cols,
                &mut cplx_cols,
            )?;
        }
    }

    let signals = if header.is_complex {
        header
            .vars
            .iter()
            .zip(cplx_cols)
            .map(|(meta, data)| Signal::new_complex(meta.name.clone(), meta.kind, data))
            .collect()
    } else {
        header
            .vars
            .iter()
            .zip(real_cols)
            .map(|(meta, data)| Signal::new_real(meta.name.clone(), meta.kind, data))
            .collect()
    };

    Ok((build_plot(header, signals), pos))
}

fn read_next_nonempty_ascii_line(
    bytes: &[u8],
    mut pos: usize,
) -> Result<Option<(&str, usize)>, SimError> {
    while let Some((raw_line, next_pos)) = read_line_bytes(bytes, pos) {
        pos = next_pos;
        let line = std::str::from_utf8(raw_line)
            .map_err(|_| SimError::RawParse("non-UTF8 bytes in ASCII .raw values".to_owned()))?;
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            return Ok(Some((trimmed, pos)));
        }
    }
    Ok(None)
}

fn push_ascii_sample(
    is_complex: bool,
    token: &str,
    var_idx: usize,
    real_cols: &mut [Vec<f64>],
    cplx_cols: &mut [Vec<Complex64>],
) -> Result<(), SimError> {
    if is_complex {
        let (re_str, im_str) = token.split_once(',').ok_or_else(|| {
            SimError::RawParse(format!("expected `re,im` complex token, got `{token}`"))
        })?;
        let re = re_str
            .trim()
            .parse::<f64>()
            .map_err(|_| SimError::RawParse(format!("invalid real part `{re_str}`")))?;
        let im = im_str
            .trim()
            .parse::<f64>()
            .map_err(|_| SimError::RawParse(format!("invalid imag part `{im_str}`")))?;
        let col = cplx_cols
            .get_mut(var_idx)
            .ok_or_else(|| SimError::RawParse("variable index out of bounds".to_owned()))?;
        col.push(Complex64::new(re, im));
    } else {
        let val = token
            .trim()
            .parse::<f64>()
            .map_err(|_| SimError::RawParse(format!("invalid real sample `{token}`")))?;
        let col = real_cols
            .get_mut(var_idx)
            .ok_or_else(|| SimError::RawParse("variable index out of bounds".to_owned()))?;
        col.push(val);
    }
    Ok(())
}

fn build_plot(header: &RawPlotHeader, signals: Vec<Signal>) -> Plot {
    let x_meta = header.vars.first();
    let default_x_scale = if x_meta.is_some_and(|m| m.kind == SignalKind::Frequency || m.log_hint)
        || header
            .plot_name
            .to_ascii_lowercase()
            .contains("ac analysis")
    {
        ScaleMode::Log10
    } else {
        ScaleMode::Linear
    };
    Plot {
        title: header.title.clone(),
        plot_name: header.plot_name.clone(),
        date: header.date.clone(),
        x_index: 0,
        default_x_scale,
        signals,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_binary_plot(
        plot_name: &str,
        flags: &str,
        vars: &[(&str, &str, &str)],
        points_real: &[Vec<f64>],
        points_cplx: &[Vec<Complex64>],
    ) -> Vec<u8> {
        let npts = if points_cplx.is_empty() {
            points_real.len()
        } else {
            points_cplx.len()
        };
        let mut hdr = format!(
            "Title: * RC test\nDate: Wed Dec 2 2026\nCommand: ngspice-47\nPlotname: {plot_name}\nFlags: {flags}\nNo. Variables: {}\nNo. Points: {npts}      \nVariables:\n",
            vars.len()
        );
        for (idx, (name, ty, extra)) in vars.iter().enumerate() {
            if extra.is_empty() {
                hdr.push_str(&format!("\t{idx}\t{name}\t{ty}\n"));
            } else {
                hdr.push_str(&format!("\t{idx}\t{name}\t{ty}\t{extra}\n"));
            }
        }
        hdr.push_str("Binary:\n");
        let mut out = hdr.into_bytes();
        if points_cplx.is_empty() {
            for pt in points_real {
                for &v in pt {
                    out.extend_from_slice(&v.to_le_bytes());
                }
            }
        } else {
            for pt in points_cplx {
                for &c in pt {
                    out.extend_from_slice(&c.re.to_le_bytes());
                    out.extend_from_slice(&c.im.to_le_bytes());
                }
            }
        }
        out
    }

    #[test]
    fn parses_multi_plot_binary_raw_including_ac_op_and_tran()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut raw = encode_binary_plot(
            "AC Analysis",
            "complex",
            &[
                ("frequency", "frequency", "grid=3"),
                ("v(out)", "voltage", ""),
            ],
            &[],
            &[
                vec![Complex64::new(100.0, 0.0), Complex64::new(0.99, -0.05)],
                vec![Complex64::new(1000.0, 0.0), Complex64::new(0.707, -0.707)],
            ],
        );
        raw.extend_from_slice(&encode_binary_plot(
            "Operating Point",
            "real",
            &[("v(in)", "voltage", ""), ("v(out)", "voltage", "")],
            &[vec![1.0, 1.0]],
            &[],
        ));
        raw.extend_from_slice(&encode_binary_plot(
            "Transient Analysis",
            "real",
            &[("time", "time", ""), ("v(out)", "voltage", "")],
            &[vec![0.0, 0.0], vec![1e-6, 0.632]],
            &[],
        ));

        let ds = parse_raw_bytes(&raw)?;
        assert_eq!(ds.plots.len(), 3);
        let ac = ds.plots.first().ok_or("missing ac plot")?;
        assert_eq!(ac.default_x_scale, ScaleMode::Log10);
        assert!(ac.signals.get(1).is_some_and(|s| s.data.is_complex()));

        let op = ds.plots.get(1).ok_or("missing op plot")?;
        assert_eq!(op.point_count(), 1);
        assert_eq!(
            op.signals.first().and_then(|s| s.data.real_at(0)),
            Some(1.0)
        );

        let tran = ds.plots.get(2).ok_or("missing tran plot")?;
        assert_eq!(tran.default_x_scale, ScaleMode::Linear);
        assert_eq!(tran.point_count(), 2);
        Ok(())
    }

    #[test]
    fn parses_ascii_complex_and_real_multiplot_with_crlf() -> Result<(), Box<dyn std::error::Error>>
    {
        let ascii = "\
Title: * RC test\r\n\
Plotname: AC Analysis\r\n\
Flags: complex\r\n\
No. Variables: 2\r\n\
No. Points: 2\r\n\
Variables:\r\n\
\t0\tfrequency\tfrequency\tgrid=3\r\n\
\t1\tv(out)\tvoltage\r\n\
Values:\r\n\
0\t1.0e+03,4.0e-314\r\n\
\t9.9e-01,-6.2e-03\r\n\
1\t1.0e+05,0.0e+00\r\n\
\t5.0e-01,-5.0e-01\r\n\
\r\n\
Title: * RC test\r\n\
Plotname: Transient Analysis\r\n\
Flags: real\r\n\
No. Variables: 2\r\n\
No. Points: 2\r\n\
Variables:\r\n\
\t0\ttime\ttime\r\n\
\t1\tv(out)\tvoltage\r\n\
Values:\r\n\
0\t0.0\r\n\
\t0.0\r\n\
1\t1e-6\r\n\
\t0.6321\r\n";

        let ds = parse_raw_bytes(ascii.as_bytes())?;
        assert_eq!(ds.plots.len(), 2);
        let ac = ds.plots.first().ok_or("missing ac")?;
        assert_eq!(ac.default_x_scale, ScaleMode::Log10);
        assert_eq!(
            ac.signal_by_name("out")
                .and_then(|(_, s)| s.data.complex_at(1)),
            Some(Complex64::new(0.5, -0.5))
        );
        let tran = ds.plots.get(1).ok_or("missing tran")?;
        assert_eq!(
            tran.signal_by_name("v(out)")
                .and_then(|(_, s)| s.data.real_at(1)),
            Some(0.6321)
        );
        Ok(())
    }

    #[test]
    fn rejects_hostile_truncated_and_overflow_raw_inputs() {
        assert!(parse_raw_bytes(b"").is_err());
        assert!(parse_raw_bytes(b"Title: x\nNo. Variables: 1\n").is_err());

        let huge_pts = b"Title: x\nPlotname: tran\nFlags: real\nNo. Variables: 2\nNo. Points: 999999999999999\nVariables:\n\t0\ttime\ttime\n\t1\tv(1)\tvoltage\nBinary:\n";
        assert!(matches!(
            parse_raw_bytes(huge_pts),
            Err(SimError::LimitExceeded(_))
        ));

        let truncated = encode_binary_plot(
            "Transient Analysis",
            "real",
            &[("time", "time", ""), ("v(1)", "voltage", "")],
            &[vec![0.0, 1.0]],
            &[],
        );
        let cut = truncated
            .get(..truncated.len().saturating_sub(4))
            .unwrap_or(&[]);
        assert!(matches!(parse_raw_bytes(cut), Err(SimError::RawParse(_))));

        let nan_x = encode_binary_plot(
            "Transient Analysis",
            "real",
            &[("time", "time", ""), ("v(1)", "voltage", "")],
            &[vec![f64::NAN, 1.0]],
            &[],
        );
        assert!(matches!(
            parse_raw_bytes(&nan_x),
            Err(SimError::Waveform(_))
        ));
    }
}
