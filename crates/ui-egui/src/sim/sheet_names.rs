// SPDX-License-Identifier: GPL-3.0-or-later
//! Probe expressions in the names of the results.
//!
//! A probe is made from the names on its sheet: `v(e3) * i(M1:D)`. On the sheet of `x1` that is
//! `v(x1.e3) * i(x1.M1:D)` in the results, and a net at a pin of the sheet is the net outside.

use lunarschem_engine::SheetSignals;

/// Longest text rewritten; longer ones are not made by a probe.
const MAX_LEN: usize = 4096;

/// `text`, an expression or its label, with the nets of every `v(..)` and the devices of every `i(..)` and
/// `p(..)` as the results call them. `None` when the results have nothing of the sheet.
pub(super) fn in_results(text: &str, names: &SheetSignals) -> Option<String> {
    if text.len() > MAX_LEN {
        return Some(text.to_owned());
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('(') {
        let (head, tail) = rest.split_at(open + 1);
        out.push_str(head);
        rest = tail;
        let is_net = match called(head) {
            Some(b'v' | b'V') => true,
            Some(b'i' | b'I' | b'p' | b'P') => false,
            _ => continue,
        };
        let Some((args, after)) = tail.split_once(')') else {
            continue;
        };
        for (at, arg) in args.split(',').enumerate() {
            if at > 0 {
                out.push_str(", ");
            }
            let arg = arg.trim();
            if is_net {
                out.push_str(&names.net(arg)?);
            } else {
                let (device, pin) = arg
                    .split_once(':')
                    .map_or((arg, None), |(d, p)| (d, Some(p)));
                out.push_str(&names.device(device)?);
                if let Some(pin) = pin {
                    out.push(':');
                    out.push_str(pin);
                }
            }
        }
        out.push(')');
        rest = after;
    }
    out.push_str(rest);
    Some(out)
}

/// The one letter that `head`, which ends in `(`, calls. `None` for a longer name or a plain bracket.
fn called(head: &str) -> Option<u8> {
    let mut before = head.bytes().rev().skip(1);
    let letter = before.next().filter(u8::is_ascii_alphabetic)?;
    let longer = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'@' | b'#' | b'$');
    (!before.next().is_some_and(longer)).then_some(letter)
}
