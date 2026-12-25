// SPDX-License-Identifier: GPL-3.0-or-later
//! The one-way route for Verilog and VHDL blocks.
//!
//! When the blocks cannot be stepped with the analog solution (an ngspice without XSPICE, no
//! simulator that can build them), the block's testbench is run on its own and its outputs are
//! replayed into the analog circuit as piecewise-linear voltage sources. Each converter the
//! netlister added on a block output becomes a source on the same analog net, with the levels
//! and edge times of the converter's logic family. Block inputs are not driven back: the
//! analog circuit cannot change what the block does, which is what makes the route one-way.

use std::collections::BTreeMap;

use ferroschem_netlist::cosim_block_lines;
use ferroschem_script::eng::{format_sig_figs, from_eng};
use ferrosignal::model::digital::{DigitalTrace, LogicWord};
use ferrosignal::{DigitalLevel, WaveformDataset};

use crate::EngineError;

/// Most points one replayed output may have.
pub const MAX_ONE_WAY_POINTS: usize = 200_000;

/// Most replayed outputs one run may have.
pub const MAX_ONE_WAY_SOURCES: usize = 4096;

/// What [`one_way_deck`] did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OneWayReport {
    /// Each source written: the analog net and the waveform trace it replays.
    pub sources: Vec<(String, String)>,
    /// Outputs left out and why, in words.
    pub warnings: Vec<String>,
}

fn invalid(message: impl Into<String>) -> EngineError {
    EngineError::InvalidParams(message.into())
}

/// A converter family's output levels and edge times, read from its `.model` line.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Levels {
    low: f64,
    high: f64,
    rise: f64,
    fall: f64,
}

fn model_value(line: &str, key: &str) -> Option<f64> {
    let at = line.find(&format!("{key}="))?;
    let rest = line.get(at + key.len() + 1..)?;
    let end = rest.find([' ', ')']).unwrap_or(rest.len());
    from_eng(rest.get(..end)?)
        .ok()
        .filter(|v| v.is_finite() && v.abs() < 1e6)
}

fn dac_levels(deck: &str) -> BTreeMap<String, Levels> {
    let mut out = BTreeMap::new();
    for line in deck.lines() {
        let Some(rest) = line.strip_prefix(".model ") else {
            continue;
        };
        let Some((name, body)) = rest.split_once(' ') else {
            continue;
        };
        if !name.starts_with("ferro_dac_") || !body.trim_start().starts_with("dac_bridge") {
            continue;
        }
        let (Some(low), Some(high), Some(rise), Some(fall)) = (
            model_value(body, "out_low"),
            model_value(body, "out_high"),
            model_value(body, "t_rise"),
            model_value(body, "t_fall"),
        ) else {
            continue;
        };
        out.insert(
            name.to_owned(),
            Levels {
                low,
                high,
                rise: rise.max(1e-15),
                fall: fall.max(1e-15),
            },
        );
    }
    out
}

/// A generated converter line, `Aferro_<kind>N [from] [to] model`.
fn converter(line: &str) -> Option<(&str, &str, &str, &str)> {
    let mut words = line.split_whitespace();
    let name = words.next()?;
    let kind = if name.starts_with("Aferro_dac") {
        "dac"
    } else if name.starts_with("Aferro_adc") {
        "adc"
    } else if name.starts_with("Aferro_bidi") {
        "bidi"
    } else {
        return None;
    };
    let from = words.next()?.strip_prefix('[')?.strip_suffix(']')?;
    let to = words.next()?.strip_prefix('[')?.strip_suffix(']')?;
    let model = words.next()?;
    Some((kind, from, to, model))
}

fn leaf(name: &str) -> &str {
    let last = name.rsplit('.').next().unwrap_or(name);
    last.split(['[', ' ']).next().unwrap_or(last).trim()
}

/// The trace for `port` of the given width: under `scope` when one is given, else the
/// deepest trace of that name and width, which is the block's own rather than the testbench's.
fn find_trace<'a>(
    traces: &[&'a DigitalTrace],
    port: &str,
    width: usize,
    scope: Option<&str>,
) -> Option<&'a DigitalTrace> {
    traces
        .iter()
        .copied()
        .filter(|t| leaf(&t.name) == port && t.width == width)
        .filter(|t| {
            scope.is_none_or(|s| {
                t.name
                    .strip_prefix(s)
                    .is_some_and(|rest| rest.starts_with('.') && rest.matches('.').count() == 1)
            })
        })
        .max_by_key(|t| t.name.matches('.').count())
}

fn level_of(word: &LogicWord, bit: usize, width: usize) -> DigitalLevel {
    let pad = width.saturating_sub(word.bits.len());
    if bit < pad {
        return DigitalLevel::Low;
    }
    word.bits
        .get(bit - pad)
        .copied()
        .unwrap_or(DigitalLevel::Unknown)
}

fn volts(level: DigitalLevel, levels: Levels) -> f64 {
    match level {
        DigitalLevel::High => levels.high,
        DigitalLevel::Low => levels.low,
        DigitalLevel::Unknown | DigitalLevel::HighZ => (levels.low + levels.high) / 2.0,
    }
}

/// The PWL points for one bit of `trace`, ramping with the family's edge times.
fn pwl_points(
    trace: &DigitalTrace,
    bit: usize,
    levels: Levels,
) -> Result<Vec<(f64, f64)>, EngineError> {
    let mut points: Vec<(f64, f64)> = Vec::new();
    let mut now = (levels.low + levels.high) / 2.0;
    for change in &trace.changes {
        let next = volts(level_of(&change.value, bit, trace.width), levels);
        let t = change.time.max(0.0);
        if points.is_empty() {
            if t > 0.0 {
                points.push((0.0, now));
            } else {
                points.push((0.0, next));
                now = next;
                continue;
            }
        }
        if (next - now).abs() < f64::EPSILON {
            continue;
        }
        let last = points.last().map_or(0.0, |p| p.0);
        let ramp = if next > now { levels.rise } else { levels.fall };
        if t > last {
            points.push((t, now));
        }
        points.push(((t + ramp).max(last + 1e-15), next));
        now = next;
        if points.len() > MAX_ONE_WAY_POINTS {
            return Err(invalid(format!(
                "`{}` changes too often to replay (more than {MAX_ONE_WAY_POINTS} points)",
                trace.name
            )));
        }
    }
    if points.is_empty() {
        points.push((0.0, now));
    }
    Ok(points)
}

fn pwl_line(name: &str, net: &str, points: &[(f64, f64)]) -> String {
    let mut line = format!("{name} {net} 0 PWL(");
    for (index, (t, v)) in points.iter().enumerate() {
        if index > 0 && index % 8 == 0 {
            line.push_str("\n+ ");
        } else if index > 0 {
            line.push(' ');
        }
        line.push_str(&format!(
            "{} {}",
            format_sig_figs(*t, 10),
            format_sig_figs(*v, 10)
        ));
    }
    line.push(')');
    line
}

/// Replace the deck's Verilog and VHDL blocks with their recorded outputs: each converter on a
/// block output becomes a PWL source on its analog net, and the blocks, the other converters
/// and their models are left out. `scope` picks the block's instance in the waveform, such as
/// `tb.dut`; without it the deepest trace with the port's name and width is used.
///
/// # Errors
/// The deck's blocks cannot be read, a block has an inout pin, an output has no recorded trace,
/// or a trace changes too often.
pub fn one_way_deck(
    deck: &str,
    waveform: &WaveformDataset,
    scope: Option<&str>,
) -> Result<(String, OneWayReport), EngineError> {
    let blocks = cosim_block_lines(deck).map_err(invalid)?;
    let traces: Vec<&DigitalTrace> = waveform
        .plots
        .iter()
        .flat_map(|p| p.digital.iter())
        .flat_map(|g| g.traces.iter())
        .collect();
    let families = dac_levels(deck);
    let mut report = OneWayReport::default();

    // Each block output node, with the trace and bit that drive it.
    let mut drives: BTreeMap<String, (&DigitalTrace, usize, String)> = BTreeMap::new();
    let mut skip_lines: Vec<usize> = Vec::new();
    for block in &blocks {
        skip_lines.extend([block.comment_line, block.comment_line + 1]);
        let [_, outputs, inouts] = &block.ports;
        if let Some((pin, _)) = inouts.first() {
            return Err(invalid(format!(
                "pin `{pin}` of `{}` goes both ways, and a one-way run can only replay outputs",
                block.instance
            )));
        }
        let [_, out_nodes, _] = &block.nodes;
        let mut at = 0usize;
        for (port, width) in outputs {
            let trace = find_trace(&traces, port, *width, scope).ok_or_else(|| {
                invalid(format!(
                    "the testbench run recorded no {width}-bit `{port}` for `{}`; record the \
                     block's outputs in its testbench, then try again",
                    block.instance
                ))
            })?;
            for bit in 0..*width {
                if let Some(node) = out_nodes.get(at + bit) {
                    let label = if *width == 1 {
                        trace.name.clone()
                    } else {
                        format!("{}[{}]", trace.name, width - 1 - bit)
                    };
                    drives.insert(node.clone(), (trace, bit, label));
                }
            }
            at += width;
        }
    }

    let mut out = String::with_capacity(deck.len());
    let mut used: Vec<String> = Vec::new();
    for (index, line) in deck.lines().enumerate() {
        if skip_lines.contains(&index) {
            continue;
        }
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix(".model ") {
            let name = rest.split_whitespace().next().unwrap_or("");
            if ["ferro_cosim_", "ferro_adc_", "ferro_dac_", "ferro_bidi_"]
                .iter()
                .any(|p| name.starts_with(p))
            {
                continue;
            }
        }
        let Some((kind, from, to, model)) = converter(trimmed) else {
            out.push_str(line);
            out.push('\n');
            continue;
        };
        match kind {
            "dac" => {
                let Some((trace, bit, label)) = drives.get(from) else {
                    report.warnings.push(format!(
                        "the converter onto `{to}` is not driven by a block output, so it is left out"
                    ));
                    continue;
                };
                let levels = families.get(model).copied().ok_or_else(|| {
                    invalid(format!(
                        "the deck has no levels for converter model `{model}`"
                    ))
                })?;
                let points = pwl_points(trace, *bit, levels)?;
                if report.sources.len() >= MAX_ONE_WAY_SOURCES {
                    return Err(invalid(format!(
                        "more than {MAX_ONE_WAY_SOURCES} outputs to replay"
                    )));
                }
                let name = format!("Vferro_oneway{}", report.sources.len());
                out.push_str(&pwl_line(&name, to, &points));
                out.push('\n');
                report.sources.push((to.to_owned(), label.clone()));
                used.push(from.to_owned());
            }
            "bidi" => {
                return Err(invalid(format!(
                    "the net `{from}` has a two-way converter, and a one-way run can only replay outputs"
                )));
            }
            _ => {}
        }
    }
    for (node, (_, _, label)) in &drives {
        if !used.contains(node) {
            report.warnings.push(format!(
                "`{label}` reaches no analog net through a converter FerroSchem added, so it is not replayed"
            ));
        }
    }
    if !blocks.is_empty() {
        // After the first line, which SPICE reads as the title.
        let header = format!(
            "* One-way run: {} block output bits replayed from the testbench run\n",
            report.sources.len()
        );
        let at = out.find('\n').map_or(out.len(), |i| i + 1);
        out.insert_str(at, &header);
    }
    Ok((out, report))
}

#[cfg(test)]
mod tests;
