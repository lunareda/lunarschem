// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Bounded recursive-descent parser and expander for xschem bus/label expressions
//! (`A[3:0]`, `A[3..0]`, `2*(A,B)`, `(A,B)*2`, `CK,ADD[3:0],ENAB`) and vectorized
//! instance pin mapping.

use serde::{Deserialize, Serialize};

use crate::NetlistError;

/// Hard cap on the number of scalar signals produced by a single [`expand_label`] call.
pub const MAX_BUS_WIDTH: usize = 4_096;

/// Hard cap on parenthesis nesting depth in [`expand_label`].
pub const MAX_BUS_DEPTH: usize = 32;

/// Result of expanding a scalar or bus net/pin/instance label into ordered scalar names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpandedLabel {
    pub items: Vec<String>,
}

impl ExpandedLabel {
    /// Total scalar signal count (`0` for empty input or `0*SIG`).
    #[must_use]
    pub fn width(&self) -> usize {
        self.items.len()
    }

    /// Return `true` when expansion produced zero items.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Return `true` when this label represents a multi-bit bus (`width() > 1`).
    #[must_use]
    pub fn is_bus(&self) -> bool {
        self.items.len() > 1
    }

    /// Join expanded scalar items with `,` (matching xschem's `expandlabel()` string output).
    #[must_use]
    pub fn as_comma_string(&self) -> String {
        self.items.join(",")
    }
}

/// Scalar signal assignments for one expanded element of a vectorized instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceBusPin {
    pub instance_name: String,
    pub signals: Vec<String>,
}

/// Parse and expand an xschem net, pin, or instance bus expression into ordered scalar names.
///
/// Supports:
/// - Comma concatenation: `CK , S1, ADD[3:0],ENAB`
/// - Bracketed ranges: `A[3:0]`, `A[0:3]`, `A[7:0:2]`, `A[1:0:4:2]`, `A[7:4,1,0]`
/// - No-bracket `..` ranges: `A[3..0]`, `A[1..0..4..2]_B`
/// - Symbolic indices preserved verbatim: `A[N]`
/// - Prefix repetition (`N * list`): `2*(A,B)` -> `A, B, A, B`
/// - Postfix per-item repetition (`list * N`): `(A,B)*2` -> `A, A, B, B`
pub fn expand_label(input: &str) -> Result<ExpandedLabel, NetlistError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(ExpandedLabel { items: Vec::new() });
    }

    let mut parser = Parser {
        src: trimmed,
        pos: 0,
        depth: 0,
    };
    let items = parser.parse_expr()?;
    parser.skip_ws();
    if parser.pos < parser.src.len() {
        return Err(parser.err(format!("unexpected trailing token `{}`", parser.rest())));
    }
    Ok(ExpandedLabel { items })
}

/// Derive the tapped net label for an xschem `bus_tap` instance (`type=bus_tap`),
/// matching `netlist.c:1333-1354`.
///
/// When `tap_lab` starts with `'['` or consists only of ASCII digits, extracts the
/// bus base name immediately preceding `'['` (after the last `','`, if any) in
/// `bus_net` and appends `tap_lab` (e.g. `"CK , S1, ADD[3:0],ENAB"` + `"[3:0]"` ->
/// `"ADD[3:0]"`, `"DIN[15..0]"` + `"0"` -> `"DIN0"`). Otherwise returns `tap_lab`.
#[must_use]
pub fn derive_bus_tap_label(bus_net: &str, tap_lab: &str) -> Option<String> {
    let tap = tap_lab.trim();
    if tap.is_empty() || tap.starts_with('#') {
        return None;
    }

    let is_slice_or_index = tap.starts_with('[') || tap.bytes().all(|b| b.is_ascii_digit());
    if !is_slice_or_index {
        return Some(tap.to_owned());
    }

    let bus_trimmed = bus_net.trim();
    let prefix = match bus_trimmed.find('[') {
        Some(bracket_idx) => bus_trimmed.get(..bracket_idx).unwrap_or(bus_trimmed),
        None => bus_trimmed,
    };
    let base = match prefix.rsplit_once(',') {
        Some((_, after_comma)) => after_comma.trim(),
        None => prefix.trim(),
    };
    if base.is_empty() {
        return Some(tap.to_owned());
    }
    Some(format!("{base}{tap}"))
}

/// A name that is not a bus expression (`bat(0v)`, `D[width-1:0]`) is one plain name, as in
/// xschem. The limits still count.
fn expand_or_literal(expr: &str) -> Result<Vec<String>, NetlistError> {
    match expand_label(expr) {
        Ok(label) => Ok(label.items),
        Err(NetlistError::BusSyntax { .. }) => Ok(vec![expr.trim().to_owned()]),
        Err(other) => Err(other),
    }
}

/// Distribute `net_expr` signals across `instance_expr` × `pin_expr` following xschem's
/// vectorized instance pin rules (`(idx * P + l) % N` when `M * P` is an integer
/// multiple of `N`, covering 1-to-1, per-instance pin bus, scalar broadcast, and
/// modulo array-instance distribution).
pub fn map_pin_bus_to_instances(
    instance_expr: &str,
    pin_expr: &str,
    net_expr: &str,
) -> Result<Vec<InstanceBusPin>, NetlistError> {
    let instances = expand_or_literal(instance_expr)?;
    let pins = expand_or_literal(pin_expr)?;
    let nets = expand_or_literal(net_expr)?;

    let m = instances.len();
    let p = pins.len();
    let n = nets.len();

    let expected = m.checked_mul(p).ok_or(NetlistError::LimitExceeded {
        limit: MAX_BUS_WIDTH,
        actual: usize::MAX,
    })?;

    if m == 0 || p == 0 || n == 0 || expected % n != 0 {
        return Err(NetlistError::BusWidthMismatch {
            instance: instance_expr.to_owned(),
            pin: pin_expr.to_owned(),
            expected,
            actual: n,
        });
    }

    let mut out = Vec::with_capacity(m);
    for (idx, inst_name) in instances.into_iter().enumerate() {
        let mut signals = Vec::with_capacity(p);
        let base = idx * p;
        for l in 0..p {
            let sig = nets.get((base + l) % n).cloned().ok_or_else(|| {
                NetlistError::BusWidthMismatch {
                    instance: instance_expr.to_owned(),
                    pin: pin_expr.to_owned(),
                    expected,
                    actual: n,
                }
            })?;
            signals.push(sig);
        }
        out.push(InstanceBusPin {
            instance_name: inst_name,
            signals,
        });
    }
    Ok(out)
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        self.src.get(self.pos..).unwrap_or("")
    }

    fn err(&self, message: impl Into<String>) -> NetlistError {
        NetlistError::BusSyntax {
            input: self.src.to_owned(),
            message: message.into(),
        }
    }

    fn skip_ws(&mut self) {
        let trimmed_len = self.rest().trim_start_matches(char::is_whitespace).len();
        self.pos = self.src.len().saturating_sub(trimmed_len);
    }

    fn peek_char(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn parse_expr(&mut self) -> Result<Vec<String>, NetlistError> {
        let mut out = self.parse_term()?;
        loop {
            self.skip_ws();
            if self.peek_char() != Some(',') {
                break;
            }
            self.pos += 1;
            let rhs = self.parse_term()?;
            let new_len = out
                .len()
                .checked_add(rhs.len())
                .ok_or(NetlistError::LimitExceeded {
                    limit: MAX_BUS_WIDTH,
                    actual: usize::MAX,
                })?;
            if new_len > MAX_BUS_WIDTH {
                return Err(NetlistError::LimitExceeded {
                    limit: MAX_BUS_WIDTH,
                    actual: new_len,
                });
            }
            out.extend(rhs);
        }
        Ok(out)
    }

    fn parse_term(&mut self) -> Result<Vec<String>, NetlistError> {
        let mut prefix_mults = Vec::new();
        while let Some(mult) = self.try_consume_prefix_mult()? {
            prefix_mults.push(mult);
        }

        let mut items = self.parse_atom()?;

        loop {
            self.skip_ws();
            if self.peek_char() != Some('*') {
                break;
            }
            self.pos += 1;
            let mult = self.parse_uint()?;
            items = repeat_per_item(&items, mult)?;
        }

        for mult in prefix_mults.into_iter().rev() {
            items = repeat_whole_list(&items, mult)?;
        }

        Ok(items)
    }

    fn try_consume_prefix_mult(&mut self) -> Result<Option<usize>, NetlistError> {
        self.skip_ws();
        let rest = self.rest();
        let digit_bytes = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digit_bytes == 0 {
            return Ok(None);
        }
        let after_digits = rest.get(digit_bytes..).unwrap_or("");
        let after_ws = after_digits.trim_start_matches(char::is_whitespace);
        if !after_ws.starts_with('*') {
            return Ok(None);
        }

        let num_str = rest.get(..digit_bytes).unwrap_or("");
        let mult = parse_usize_bounded(num_str)?;
        let ws_len = after_digits.len().saturating_sub(after_ws.len());
        self.pos += digit_bytes + ws_len + 1;
        Ok(Some(mult))
    }

    fn parse_uint(&mut self) -> Result<usize, NetlistError> {
        self.skip_ws();
        let rest = self.rest();
        let digit_bytes = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digit_bytes == 0 {
            return Err(self.err("expected positive integer multiplier after `*`"));
        }
        let num_str = rest.get(..digit_bytes).unwrap_or("");
        let val = parse_usize_bounded(num_str)?;
        self.pos += digit_bytes;
        Ok(val)
    }

    fn parse_atom(&mut self) -> Result<Vec<String>, NetlistError> {
        self.skip_ws();
        if self.peek_char() == Some('(') {
            if self.depth >= MAX_BUS_DEPTH {
                return Err(self.err(format!(
                    "parenthesis nesting depth exceeds cap of {MAX_BUS_DEPTH}"
                )));
            }
            self.pos += 1;
            self.depth += 1;
            let inner = self.parse_expr()?;
            self.skip_ws();
            if self.peek_char() != Some(')') {
                return Err(self.err("unclosed `(` in bus expression"));
            }
            self.pos += 1;
            self.depth -= 1;
            return Ok(inner);
        }

        let ident = self.consume_ident()?;
        if self.peek_char() != Some('[') {
            return Ok(vec![ident.to_owned()]);
        }

        self.pos += 1;
        let bracket_start = self.pos;
        let rest_after_open = self.rest();
        let mut close_offset = None;
        for (idx, ch) in rest_after_open.char_indices() {
            if ch == '[' {
                return Err(self.err("nested `[` inside bus index"));
            }
            if ch == ']' {
                close_offset = Some(idx);
                break;
            }
        }
        let Some(end_rel) = close_offset else {
            return Err(self.err("unclosed `[` in bus expression"));
        };
        let inner = self
            .src
            .get(bracket_start..bracket_start + end_rel)
            .unwrap_or("")
            .trim();
        self.pos = bracket_start + end_rel + 1;

        let trailer = self.consume_optional_ident();
        expand_bracket_index(ident, inner, trailer, self.src)
    }

    fn consume_ident(&mut self) -> Result<&'a str, NetlistError> {
        let rest = self.rest();
        let end = rest
            .char_indices()
            .find(|&(_, ch)| ch.is_whitespace() || is_bus_delim(ch))
            .map_or(rest.len(), |(idx, _)| idx);
        if end == 0 {
            return Err(self.err("expected signal or bus identifier"));
        }
        let ident = rest.get(..end).unwrap_or("");
        self.pos += end;
        Ok(ident)
    }

    fn consume_optional_ident(&mut self) -> &'a str {
        let rest = self.rest();
        let end = rest
            .char_indices()
            .find(|&(_, ch)| ch.is_whitespace() || is_bus_delim(ch))
            .map_or(rest.len(), |(idx, _)| idx);
        let tok = rest.get(..end).unwrap_or("");
        self.pos += end;
        tok
    }
}

const fn is_bus_delim(ch: char) -> bool {
    matches!(ch, ',' | '*' | '(' | ')' | '[' | ']')
}

fn parse_usize_bounded(digits: &str) -> Result<usize, NetlistError> {
    digits
        .parse::<usize>()
        .map_err(|_| NetlistError::LimitExceeded {
            limit: MAX_BUS_WIDTH,
            actual: usize::MAX,
        })
}

fn repeat_whole_list(items: &[String], mult: usize) -> Result<Vec<String>, NetlistError> {
    if mult == 0 || items.is_empty() {
        return Ok(Vec::new());
    }
    let total = items
        .len()
        .checked_mul(mult)
        .ok_or(NetlistError::LimitExceeded {
            limit: MAX_BUS_WIDTH,
            actual: usize::MAX,
        })?;
    if total > MAX_BUS_WIDTH {
        return Err(NetlistError::LimitExceeded {
            limit: MAX_BUS_WIDTH,
            actual: total,
        });
    }
    let mut out = Vec::with_capacity(total);
    for _ in 0..mult {
        out.extend(items.iter().cloned());
    }
    Ok(out)
}

fn repeat_per_item(items: &[String], mult: usize) -> Result<Vec<String>, NetlistError> {
    if mult == 0 || items.is_empty() {
        return Ok(Vec::new());
    }
    let total = items
        .len()
        .checked_mul(mult)
        .ok_or(NetlistError::LimitExceeded {
            limit: MAX_BUS_WIDTH,
            actual: usize::MAX,
        })?;
    if total > MAX_BUS_WIDTH {
        return Err(NetlistError::LimitExceeded {
            limit: MAX_BUS_WIDTH,
            actual: total,
        });
    }
    let mut out = Vec::with_capacity(total);
    for item in items {
        for _ in 0..mult {
            out.push(item.clone());
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy)]
enum IndexRangeSpec {
    Single(i64),
    Range {
        start: i64,
        end: i64,
        step: i64,
    },
    Repeated {
        start: i64,
        end: i64,
        offset: i64,
        reps: usize,
    },
}

impl IndexRangeSpec {
    fn count(self) -> Result<usize, NetlistError> {
        let count_u64 = match self {
            Self::Single(_) => 1,
            Self::Range { start, end, step } => {
                let step_u64 = u64::try_from(step).unwrap_or(1);
                start.abs_diff(end) / step_u64 + 1
            }
            Self::Repeated {
                start, end, reps, ..
            } => {
                let span = start.abs_diff(end) + 1;
                let reps_u64 = u64::try_from(reps).unwrap_or(u64::MAX);
                span.checked_mul(reps_u64)
                    .ok_or(NetlistError::LimitExceeded {
                        limit: MAX_BUS_WIDTH,
                        actual: usize::MAX,
                    })?
            }
        };
        usize::try_from(count_u64).map_err(|_| NetlistError::LimitExceeded {
            limit: MAX_BUS_WIDTH,
            actual: usize::MAX,
        })
    }

    fn emit_into(
        self,
        ident: &str,
        trailer: &str,
        no_bracket: bool,
        src: &str,
        out: &mut Vec<String>,
    ) -> Result<(), NetlistError> {
        let push_idx = |val: i64, dst: &mut Vec<String>| {
            if no_bracket {
                dst.push(format!("{ident}{val}{trailer}"));
            } else {
                dst.push(format!("{ident}[{val}]{trailer}"));
            }
        };

        match self {
            Self::Single(idx) => push_idx(idx, out),
            Self::Range { start, end, step } => {
                let dir: i64 = if end >= start { 1 } else { -1 };
                let count = self.count()?;
                for k in 0..count {
                    let k_i64 = i64::try_from(k).map_err(|_| NetlistError::BusSyntax {
                        input: src.to_owned(),
                        message: "index overflow".into(),
                    })?;
                    let val = start
                        .checked_add(
                            k_i64
                                .checked_mul(step)
                                .and_then(|s| s.checked_mul(dir))
                                .ok_or_else(|| NetlistError::BusSyntax {
                                    input: src.to_owned(),
                                    message: "bus index arithmetic overflow".into(),
                                })?,
                        )
                        .ok_or_else(|| NetlistError::BusSyntax {
                            input: src.to_owned(),
                            message: "bus index arithmetic overflow".into(),
                        })?;
                    push_idx(val, out);
                }
            }
            Self::Repeated {
                start,
                end,
                offset,
                reps,
            } => {
                let dir: i64 = if end >= start { 1 } else { -1 };
                let span = start.abs_diff(end) + 1;
                for r in 0..reps {
                    let r_i64 = i64::try_from(r).map_err(|_| NetlistError::BusSyntax {
                        input: src.to_owned(),
                        message: "repetition overflow".into(),
                    })?;
                    let rep_offset =
                        r_i64
                            .checked_mul(offset)
                            .ok_or_else(|| NetlistError::BusSyntax {
                                input: src.to_owned(),
                                message: "bus offset arithmetic overflow".into(),
                            })?;
                    for k in 0..span {
                        let k_i64 = i64::try_from(k).map_err(|_| NetlistError::BusSyntax {
                            input: src.to_owned(),
                            message: "index overflow".into(),
                        })?;
                        let val = start
                            .checked_add(
                                k_i64
                                    .checked_mul(dir)
                                    .and_then(|d| d.checked_add(rep_offset))
                                    .ok_or_else(|| NetlistError::BusSyntax {
                                        input: src.to_owned(),
                                        message: "bus index arithmetic overflow".into(),
                                    })?,
                            )
                            .ok_or_else(|| NetlistError::BusSyntax {
                                input: src.to_owned(),
                                message: "bus index arithmetic overflow".into(),
                            })?;
                        push_idx(val, out);
                    }
                }
            }
        }
        Ok(())
    }
}

fn expand_bracket_index(
    ident: &str,
    inner: &str,
    trailer: &str,
    src: &str,
) -> Result<Vec<String>, NetlistError> {
    if inner.is_empty() {
        return Err(NetlistError::BusSyntax {
            input: src.to_owned(),
            message: "empty `[]` bus index".into(),
        });
    }

    let has_colon = inner.contains(':');
    let has_dots = inner.contains("..");
    if has_colon && has_dots {
        return Err(NetlistError::BusSyntax {
            input: src.to_owned(),
            message: "cannot mix `:` and `..` inside a single `[...]`".into(),
        });
    }

    // Preserve single symbolic non-numeric identifiers such as `A[N]` verbatim.
    if !has_colon && !has_dots && !inner.contains(',') && inner.parse::<i64>().is_err() {
        let is_valid_symbolic = inner
            .chars()
            .all(|ch| !ch.is_whitespace() && !is_bus_delim(ch));
        if is_valid_symbolic {
            return Ok(vec![format!("{ident}[{inner}]{trailer}")]);
        }
        return Err(NetlistError::BusSyntax {
            input: src.to_owned(),
            message: format!("invalid bus index `{inner}`"),
        });
    }

    let no_bracket = has_dots;
    let sep = if no_bracket { ".." } else { ":" };
    let mut specs = Vec::new();
    let mut total_width: usize = 0;

    for raw_part in inner.split(',') {
        let part = raw_part.trim();
        if part.is_empty() {
            return Err(NetlistError::BusSyntax {
                input: src.to_owned(),
                message: "empty element inside `[...]`".into(),
            });
        }
        let spec = parse_index_spec(part, sep, src)?;
        let part_count = spec.count()?;
        total_width = total_width
            .checked_add(part_count)
            .ok_or(NetlistError::LimitExceeded {
                limit: MAX_BUS_WIDTH,
                actual: usize::MAX,
            })?;
        if total_width > MAX_BUS_WIDTH {
            return Err(NetlistError::LimitExceeded {
                limit: MAX_BUS_WIDTH,
                actual: total_width,
            });
        }
        specs.push(spec);
    }

    let mut out = Vec::with_capacity(total_width);
    for spec in specs {
        spec.emit_into(ident, trailer, no_bracket, src, &mut out)?;
    }
    Ok(out)
}

fn parse_index_spec(part: &str, sep: &str, src: &str) -> Result<IndexRangeSpec, NetlistError> {
    let fields: Vec<&str> = part.split(sep).map(str::trim).collect();
    let parse_i64 = |s: &str| -> Result<i64, NetlistError> {
        s.parse::<i64>().map_err(|_| NetlistError::BusSyntax {
            input: src.to_owned(),
            message: format!("invalid integer `{s}` in bus range `{part}`"),
        })
    };

    match fields.as_slice() {
        [single] => Ok(IndexRangeSpec::Single(parse_i64(single)?)),
        [start, end] => Ok(IndexRangeSpec::Range {
            start: parse_i64(start)?,
            end: parse_i64(end)?,
            step: 1,
        }),
        [start, end, step] => {
            let step_val = parse_i64(step)?;
            if step_val <= 0 {
                return Err(NetlistError::BusSyntax {
                    input: src.to_owned(),
                    message: format!("bus step must be > 0 in `{part}`"),
                });
            }
            Ok(IndexRangeSpec::Range {
                start: parse_i64(start)?,
                end: parse_i64(end)?,
                step: step_val,
            })
        }
        [start, end, offset, reps] => {
            let reps_val = parse_i64(reps)?;
            if reps_val < 0 {
                return Err(NetlistError::BusSyntax {
                    input: src.to_owned(),
                    message: format!("bus repetition count must be >= 0 in `{part}`"),
                });
            }
            let reps_usize =
                usize::try_from(reps_val).map_err(|_| NetlistError::LimitExceeded {
                    limit: MAX_BUS_WIDTH,
                    actual: usize::MAX,
                })?;
            Ok(IndexRangeSpec::Repeated {
                start: parse_i64(start)?,
                end: parse_i64(end)?,
                offset: parse_i64(offset)?,
                reps: reps_usize,
            })
        }
        _ => Err(NetlistError::BusSyntax {
            input: src.to_owned(),
            message: format!("malformed bus index specification `{part}`"),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_scalars_ranges_steps_repeats_and_nobracket_forms() -> Result<(), NetlistError> {
        assert!(expand_label("   ")?.is_empty());
        assert_eq!(expand_label("0")?.items, vec!["0"]);
        assert_eq!(expand_label("VDD")?.items, vec!["VDD"]);

        let desc = expand_label("A[3:0]")?;
        assert!(desc.is_bus());
        assert_eq!(desc.width(), 4);
        assert_eq!(desc.items, vec!["A[3]", "A[2]", "A[1]", "A[0]"]);
        assert_eq!(desc.as_comma_string(), "A[3],A[2],A[1],A[0]");

        assert_eq!(
            expand_label("A[0:3]")?.items,
            vec!["A[0]", "A[1]", "A[2]", "A[3]"]
        );
        assert_eq!(
            expand_label("A[7:0:2]")?.items,
            vec!["A[7]", "A[5]", "A[3]", "A[1]"]
        );
        assert_eq!(
            expand_label("A[0:6:2]")?.items,
            vec!["A[0]", "A[2]", "A[4]", "A[6]"]
        );
        assert_eq!(
            expand_label("A[1:0:4:2]")?.items,
            vec!["A[1]", "A[0]", "A[5]", "A[4]"]
        );
        assert_eq!(
            expand_label("A[7:4,1,0]")?.items,
            vec!["A[7]", "A[6]", "A[5]", "A[4]", "A[1]", "A[0]"]
        );

        assert_eq!(expand_label("A[3..0]")?.items, vec!["A3", "A2", "A1", "A0"]);
        assert_eq!(
            expand_label("A[1..0..4..2]_B")?.items,
            vec!["A1_B", "A0_B", "A5_B", "A4_B"]
        );
        assert_eq!(expand_label("A[1:0]_N")?.items, vec!["A[1]_N", "A[0]_N"]);
        assert_eq!(expand_label("A[N]")?.items, vec!["A[N]"]);
        Ok(())
    }

    #[test]
    fn expands_concatenation_and_prefix_vs_postfix_multipliers() -> Result<(), NetlistError> {
        assert_eq!(
            expand_label("CK , S1, ADD[3:0],ENAB")?.items,
            vec!["CK", "S1", "ADD[3]", "ADD[2]", "ADD[1]", "ADD[0]", "ENAB"]
        );
        assert_eq!(
            expand_label("4*VDD")?.items,
            vec!["VDD", "VDD", "VDD", "VDD"]
        );
        assert_eq!(expand_label("2*(A,B)")?.items, vec!["A", "B", "A", "B"]);
        assert_eq!(expand_label("(A,B)*2")?.items, vec!["A", "A", "B", "B"]);
        assert_eq!(
            expand_label("A[1:0]*2")?.items,
            vec!["A[1]", "A[1]", "A[0]", "A[0]"]
        );
        assert_eq!(
            expand_label("2*A[1:0]*2")?.items,
            vec![
                "A[1]", "A[1]", "A[0]", "A[0]", "A[1]", "A[1]", "A[0]", "A[0]"
            ]
        );
        assert!(expand_label("0*A")?.is_empty());
        assert!(expand_label("A*0")?.is_empty());
        Ok(())
    }

    #[test]
    fn rejects_hostile_widths_deep_parens_and_syntax_errors() {
        assert!(matches!(
            expand_label("A[0:999999999]"),
            Err(NetlistError::LimitExceeded {
                limit: MAX_BUS_WIDTH,
                ..
            })
        ));
        assert!(matches!(
            expand_label("10000*VDD"),
            Err(NetlistError::LimitExceeded {
                limit: MAX_BUS_WIDTH,
                ..
            })
        ));

        let deep = format!("{}A{}", "(".repeat(40), ")".repeat(40));
        assert!(matches!(
            expand_label(&deep),
            Err(NetlistError::BusSyntax { .. })
        ));

        for bad in [
            "A[3:0:0]",
            "A[3:]",
            "A[]",
            "(A,B",
            "A,",
            "2*",
            "A*bad",
            "A[1:0,2..3]",
        ] {
            assert!(
                matches!(expand_label(bad), Err(NetlistError::BusSyntax { .. })),
                "expected BusSyntax for `{bad}`"
            );
        }
    }

    #[test]
    fn derives_bus_tap_labels_matching_xschem_rules() {
        assert_eq!(
            derive_bus_tap_label("DATA[15:0]", "[7:4]").as_deref(),
            Some("DATA[7:4]")
        );
        assert_eq!(
            derive_bus_tap_label("CK , S1, ADD[3:0],ENAB", "[3:0]").as_deref(),
            Some("ADD[3:0]")
        );
        assert_eq!(
            derive_bus_tap_label("DIN[15..0]", "0").as_deref(),
            Some("DIN0")
        );
        assert_eq!(
            derive_bus_tap_label("CK , S1, ADD[3:0],ENAB", "S1").as_deref(),
            Some("S1")
        );
        assert_eq!(derive_bus_tap_label("DATA[15:0]", "#net1"), None);
    }

    #[test]
    fn maps_vectorized_instances_pins_and_detects_width_mismatch() -> Result<(), NetlistError> {
        let one_to_one = map_pin_bus_to_instances("R5[3:0]", "P", "DATA[3:0]")?;
        assert_eq!(
            one_to_one,
            vec![
                InstanceBusPin {
                    instance_name: "R5[3]".into(),
                    signals: vec!["DATA[3]".into()],
                },
                InstanceBusPin {
                    instance_name: "R5[2]".into(),
                    signals: vec!["DATA[2]".into()],
                },
                InstanceBusPin {
                    instance_name: "R5[1]".into(),
                    signals: vec!["DATA[1]".into()],
                },
                InstanceBusPin {
                    instance_name: "R5[0]".into(),
                    signals: vec!["DATA[0]".into()],
                },
            ]
        );

        let scalar_broadcast = map_pin_bus_to_instances("R5[3:0]", "M", "0")?;
        assert_eq!(scalar_broadcast.len(), 4);
        assert!(scalar_broadcast.iter().all(|e| e.signals == vec!["0"]));

        let multi_pin_broadcast = map_pin_bus_to_instances("X[1:0]", "D[1:0]", "BUS[1:0]")?;
        assert_eq!(multi_pin_broadcast[0].signals, vec!["BUS[1]", "BUS[0]"]);
        assert_eq!(multi_pin_broadcast[1].signals, vec!["BUS[1]", "BUS[0]"]);

        assert!(matches!(
            map_pin_bus_to_instances("R5[3:0]", "P", "DATA[2:0]"),
            Err(NetlistError::BusWidthMismatch {
                expected: 4,
                actual: 3,
                ..
            })
        ));

        let modulo_array = map_pin_bus_to_instances("C3[255:0]", "p", "NET[31:0]")?;
        assert_eq!(modulo_array.len(), 256);
        assert_eq!(modulo_array[0].instance_name, "C3[255]");
        assert_eq!(modulo_array[0].signals, vec!["NET[31]"]);
        assert_eq!(modulo_array[31].signals, vec!["NET[0]"]);
        assert_eq!(modulo_array[32].signals, vec!["NET[31]"]);
        assert_eq!(modulo_array[255].instance_name, "C3[0]");
        assert_eq!(modulo_array[255].signals, vec!["NET[0]"]);

        let multi_pin_modulo = map_pin_bus_to_instances("X[3:0]", "D[1:0]", "B[3:0]")?;
        assert_eq!(multi_pin_modulo.len(), 4);
        assert_eq!(multi_pin_modulo[0].signals, vec!["B[3]", "B[2]"]);
        assert_eq!(multi_pin_modulo[1].signals, vec!["B[1]", "B[0]"]);
        assert_eq!(multi_pin_modulo[2].signals, vec!["B[3]", "B[2]"]);
        assert_eq!(multi_pin_modulo[3].signals, vec!["B[1]", "B[0]"]);
        Ok(())
    }
}
