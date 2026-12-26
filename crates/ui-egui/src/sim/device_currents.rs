// SPDX-License-Identifier: GPL-3.0-or-later
//! Matching a probed device current to the name ngspice saved it under.
//!
//! A probe asks for `i(M1:D)`: instance `M1`, pin `D`. A primitive MOSFET is saved under a
//! name the waveform library already understands (`i(@m1[id])`). A PDK transistor is a
//! subcircuit instead: the netlist line is `XM1 ... sky130_fd_pr__nfet_01v8` and ngspice saves
//! the transistor inside it as `i(@m.xm1.msky130_fd_pr__nfet_01v8[id])` (issue #17).
//! [`map_device_currents`] rewrites each `i(...)` in a probe expression that the plot cannot
//! resolve to the saved signal of the device inside that instance.

use lunarwave::expr::resolve_trace_signal;
use lunarwave::{Plot, SignalData};

/// Longest probe expression rewritten; longer ones are left alone.
const MAX_EXPR_LEN: usize = 4096;

/// `expr` with every unresolvable `i(NAME)` / `i(NAME:PIN)` replaced by the saved signal of the
/// device inside instance `NAME`, when there is one.
#[must_use]
pub(crate) fn map_device_currents(plot: &Plot, expr: &str) -> String {
    if expr.len() > MAX_EXPR_LEN {
        return expr.to_owned();
    }
    let mut out = String::with_capacity(expr.len());
    let mut rest = expr;
    while let Some(start) = find_current_call(rest) {
        let (before, call) = rest.split_at(start);
        out.push_str(before);
        let Some(close) = call.find(')') else {
            out.push_str(call);
            return out;
        };
        let whole = call.get(..=close).unwrap_or(call);
        let arg = call.get(2..close).unwrap_or("").trim();
        let saved = saved_name(plot, whole, arg);
        out.push_str(&source_from_drain(plot, arg, &saved).unwrap_or(saved));
        rest = call.get(close + 1..).unwrap_or("");
    }
    out.push_str(rest);
    out
}

/// `whole`, which is `i(arg)`, or the name that the plot has for it when it cannot find that.
fn saved_name(plot: &Plot, whole: &str, arg: &str) -> String {
    let unknown = resolve_trace_signal(plot, whole).is_err();
    let saved = unknown.then(|| saved_current(plot, arg)).flatten();
    saved.unwrap_or_else(|| whole.to_owned())
}

/// The source current of a transistor whose model gives only that of its drain, for `arg` `M1:S` saved
/// as `saved`. ngspice saves zeros for such a source (BSIM3 and BSIM4, as in most PDKs); what goes in at
/// the drain comes out there.
fn source_from_drain(plot: &Plot, arg: &str, saved: &str) -> Option<String> {
    let (device, _) = arg
        .split_once(':')
        .filter(|(_, pin)| pin.trim().eq_ignore_ascii_case("S"))?;
    let flows = |name: &str| {
        let signal = resolve_trace_signal(plot, name).ok()?;
        Some(match &signal.data {
            SignalData::Real(v) => v.iter().any(|x| *x != 0.0),
            SignalData::Complex(v) => v.iter().any(|x| x.magnitude() != 0.0),
            SignalData::Digital(_) => false,
        })
    };
    if flows(saved)? {
        return None;
    }
    let drain = format!("{}:D", device.trim());
    let drain = saved_name(plot, &format!("i({drain})"), &drain);
    flows(&drain)?.then(|| format!("(-{drain})"))
}

/// Whether the plot has any device currents at all, so a missing one can be told apart from
/// device currents not being saved.
#[must_use]
pub(crate) fn has_device_currents(plot: &Plot) -> bool {
    plot.signals
        .iter()
        .any(|s| split_device_signal(&s.name).is_some())
}

/// Byte offset of the next `i(` that starts a call (not the tail of a longer name).
fn find_current_call(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    (0..bytes.len().saturating_sub(1)).find(|&i| {
        matches!(bytes.get(i), Some(b'i' | b'I'))
            && bytes.get(i + 1) == Some(&b'(')
            && (i == 0 || bytes.get(i - 1).is_none_or(|b| !is_name_byte(*b)))
    })
}

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'@' | b'#' | b'$')
}

/// The saved signal for `arg` (`M1`, `M1:D` or `x1.M1:D`) of the device inside instance `M1`
/// (netlisted as `M1` or, as a subcircuit, `XM1`), or of `M1` itself on the sheet of `x1`.
fn saved_current(plot: &Plot, arg: &str) -> Option<String> {
    let (dev, pin) = match arg.split_once(':') {
        Some((d, p)) => (d.trim(), Some(p.trim())),
        None => (arg, None),
    };
    if dev.is_empty() || dev.starts_with('@') {
        return None;
    }
    // `x1.xa.M1`: the device `M1` on the sheet of `xa` in `x1`.
    let (sheet, dev) = dev
        .rsplit_once('.')
        .map_or((None, dev), |(s, d)| (Some(s), d));
    let sheet: Vec<&str> = sheet.into_iter().flat_map(|s| s.split('.')).collect();
    let wrapped = format!("x{dev}");
    if pin.is_none()
        && let Some(part) = part_in_series(plot, &sheet, [&wrapped, dev])
    {
        return Some(part);
    }
    let fields: Vec<String> = match pin {
        Some(p) => vec![format!("i{}", p.to_ascii_lowercase())],
        None => vec!["i".to_owned(), "id".to_owned()],
    };
    plot.signals
        .iter()
        .find(|s| {
            let Some((path, field)) = split_device_signal(&s.name) else {
                return false;
            };
            // `<device letter>.<sheets>.<instance>.<device inside it>`: only a device directly inside
            // the instance is this probe's. A primitive on a sheet has nothing inside.
            let mut segments = path.split('.');
            let _letter = segments.next();
            let same = |s: &&str| segments.next().is_some_and(|p| p.eq_ignore_ascii_case(s));
            if !sheet.iter().all(same) {
                return false;
            }
            let instance = segments.next().unwrap_or("");
            let inner = segments.next().unwrap_or("");
            (instance.eq_ignore_ascii_case(&wrapped) || instance.eq_ignore_ascii_case(dev))
                && (!inner.is_empty() || !sheet.is_empty())
                && segments.next().is_none()
                && fields.iter().any(|f| field.eq_ignore_ascii_case(f))
        })
        .map(|s| s.name.clone())
        .or_else(|| {
            // A source or inductor inside a sheet: `i(v.x1.v1)`.
            let letter = dev
                .get(..1)
                .filter(|_| !sheet.is_empty() && pin.is_none())?;
            let name = format!("i({letter}.{}.{dev})", sheet.join("."));
            let mut signals = plot.signals.iter();
            let found = signals.find(|s| s.name.eq_ignore_ascii_case(&name))?;
            Some(found.name.clone())
        })
}

/// The current of a part that a PDK resistor, the instance on `sheet` with one of `names`, is made of. They
/// are in series, at any depth, and saved as resistors or, where the resistance depends on the voltage,
/// as sources.
fn part_in_series(plot: &Plot, sheet: &[&str], names: [&str; 2]) -> Option<String> {
    let mut signals = plot.signals.iter();
    let part = signals.find(|s| {
        let Some((path, field)) = split_device_signal(&s.name) else {
            return false;
        };
        let mut segments = path.split('.');
        let letter = segments.next().unwrap_or("");
        let mut sheets = sheet.iter();
        let same = |s: &&str| segments.next().is_some_and(|p| p.eq_ignore_ascii_case(s));
        field.eq_ignore_ascii_case("i")
            && ["r", "b"].iter().any(|l| letter.eq_ignore_ascii_case(l))
            && sheets.all(same)
            && segments
                .next()
                .is_some_and(|p| names.iter().any(|n| p.eq_ignore_ascii_case(n)))
            && segments.next().is_some()
    });
    part.map(|s| s.name.clone())
}

/// `(path, field)` of a saved device quantity `i(@path[field])` or `@path[field]`.
fn split_device_signal(name: &str) -> Option<(&str, &str)> {
    let inner = name
        .strip_prefix("i(")
        .or_else(|| name.strip_prefix("I("))
        .and_then(|n| n.strip_suffix(')'))
        .unwrap_or(name);
    let body = inner.strip_prefix('@')?;
    let open = body.find('[')?;
    let field = body.get(open + 1..)?.strip_suffix(']')?;
    let path = body.get(..open)?;
    (!path.is_empty() && field.to_ascii_lowercase().starts_with('i')).then_some((path, field))
}

#[cfg(test)]
mod tests {
    use lunarwave::{Plot, ScaleMode, Signal, SignalKind};

    use super::*;

    fn plot(names: &[&str]) -> Plot {
        Plot {
            title: String::new(),
            plot_name: "Transient Analysis".to_owned(),
            date: String::new(),
            x_index: 0,
            default_x_scale: ScaleMode::Linear,
            signals: names
                .iter()
                .map(|n| Signal::new_real(*n, SignalKind::Current, vec![1.0, 2.0]))
                .collect(),
            corner: None,
            source_points: None,
            downsampled: false,
            digital: Vec::new(),
        }
    }

    /// Issue #17: `i(M1:B)` on a PDK transistor (a subcircuit `XM1`) must find the current
    /// ngspice saved for the transistor inside it.
    #[test]
    fn pin_currents_of_a_subcircuit_transistor_map_to_the_saved_device() {
        let p = plot(&[
            "time",
            "v(net1)",
            "i(v1)",
            "i(@m.xm1.msky130_fd_pr__nfet_g5v0d10v5[id])",
            "i(@m.xm1.msky130_fd_pr__nfet_g5v0d10v5[ib])",
            "i(@m.x2.xm1.msky130_fd_pr__nfet_01v8[ib])",
        ]);
        assert_eq!(
            map_device_currents(&p, "i(M1:B)"),
            "i(@m.xm1.msky130_fd_pr__nfet_g5v0d10v5[ib])"
        );
        assert_eq!(
            map_device_currents(&p, "v(net1) * i(M1:D)"),
            "v(net1) * i(@m.xm1.msky130_fd_pr__nfet_g5v0d10v5[id])"
        );
        assert!(resolve_trace_signal(&p, &map_device_currents(&p, "v(net1) * i(M1:D)")).is_ok());
        // Names the plot already resolves, and unknown devices, stay as they are.
        assert_eq!(map_device_currents(&p, "i(v1)"), "i(v1)");
        assert_eq!(map_device_currents(&p, "i(M7:D)"), "i(M7:D)");
        assert!(has_device_currents(&p));
        assert!(!has_device_currents(&plot(&["time", "v(a)", "i(v1)"])));
    }

    /// On the sheet of a block a device has the path to it in front, and a primitive or a source is
    /// saved without a device inside.
    #[test]
    fn currents_on_the_sheet_of_a_block_map_to_the_saved_device() {
        let p = plot(&[
            "time",
            "i(v1)",
            "i(@m.xm1.mnfet[id])",
            "i(@m.x1.xa.xm1.mnfet[id])",
            "i(@m.x1.m2[id])",
            "i(@m.x2.m2[id])",
            "i(v.x1.v1)",
        ]);
        for (asked, saved) in [
            ("i(x1.xa.M1:D)", "i(@m.x1.xa.xm1.mnfet[id])"),
            ("i(x1.M2:D)", "i(@m.x1.m2[id])"),
            ("i(x2.M2)", "i(@m.x2.m2[id])"),
            ("i(x1.V1)", "i(v.x1.v1)"),
            // Not the one of another sheet.
            ("i(x1.M1:D)", "i(x1.M1:D)"),
            ("i(x2.V1)", "i(x2.V1)"),
        ] {
            assert_eq!(map_device_currents(&p, asked), saved, "{asked}");
        }
    }

    /// ngspice has only the drain current of a BSIM transistor, and saves zeros for its source.
    #[test]
    fn the_source_current_comes_from_the_drain_when_the_model_has_none() -> Result<(), String> {
        let mut p = plot(&[
            "time",
            "i(@m.xm1.mnfet[id])",
            "i(@m.xm1.mnfet[is])",
            "i(@m.x1.xm2.mpfet[id])",
            "i(@m.x1.xm2.mpfet[is])",
            "i(@m3[id])",
            "i(@m3[is])",
            "i(@m4[id])",
            "i(@m4[is])",
        ]);
        for signal in &mut p.signals {
            // `m4` is of a model that has it.
            if signal.name.ends_with("[is])") && !signal.name.contains("m4") {
                signal.data = SignalData::Real(vec![0.0, 0.0]);
            }
        }
        for asked in ["i(M1:S)", "i(x1.M2:S)", "i(M3:S)"] {
            let mapped = map_device_currents(&p, asked);
            let signal = resolve_trace_signal(&p, &mapped).map_err(|e| format!("{mapped}: {e}"))?;
            assert_eq!(signal.data, SignalData::Real(vec![-1.0, -2.0]), "{mapped}");
        }
        assert_eq!(map_device_currents(&p, "i(M4:S)"), "i(M4:S)");
        assert_eq!(map_device_currents(&p, "i(M1:D)"), "i(@m.xm1.mnfet[id])");
        Ok(())
    }

    /// A PDK resistor is made of parts in series, some of them in a subcircuit of their own. Each has the
    /// current from the first pin to the second; the capacitors and diodes beside them do not. Compared
    /// with ammeters at the pins for the resistors of SKY130 and GF180.
    #[test]
    fn a_resistor_made_of_parts_has_the_current_of_those_in_series() {
        let p = plot(&[
            "time",
            "i(@c.x1.xr2.c1[i])",
            "i(@b.x1.xr2.brhrpoly_0p69[i])",
            "i(@b.x1.xr2.brend[i])",
            "i(@c.x1.xrs.xsky130_fd_pr__res_xhigh_po_0p35.c1[i])",
            "i(@b.x1.xrs.xsky130_fd_pr__res_xhigh_po_0p35.brbody[i])",
            "i(@d.xr7.d0[id])",
            "i(@r.xr7.r0[i])",
            "i(@c.xc1.c0[i])",
        ]);
        for (asked, saved) in [
            ("i(x1.R2)", "i(@b.x1.xr2.brhrpoly_0p69[i])"),
            ("-i(x1.R2)", "-i(@b.x1.xr2.brhrpoly_0p69[i])"),
            (
                "i(x1.RS)",
                "i(@b.x1.xrs.xsky130_fd_pr__res_xhigh_po_0p35.brbody[i])",
            ),
            ("i(R7)", "i(@r.xr7.r0[i])"),
            ("i(C1)", "i(@c.xc1.c0[i])"),
            ("i(R2)", "i(R2)"),
        ] {
            assert_eq!(map_device_currents(&p, asked), saved, "{asked}");
        }
    }
}
