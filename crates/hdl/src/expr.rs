// SPDX-License-Identifier: GPL-3.0-or-later
//! A small integer expression evaluator for port ranges such as `WIDTH-1:0`.
//!
//! The header readers only need the width of each port, and widths are usually written
//! with parameters: `[WIDTH-1:0]`, `(2**N - 1 downto 0)`, `[$clog2(DEPTH)-1:0]`. This
//! evaluator handles integers, names looked up in the parameter defaults, the arithmetic
//! operators, parentheses and `$clog2`. Anything else gives `None`, and the port keeps its
//! range as text: the simulator is the judge of the rest.
//!
//! It is a recursive descent parser (one function per precedence level) with a depth cap,
//! so hostile input such as ten thousand opening brackets returns `None` instead of
//! overflowing the stack.

/// Deepest nesting of brackets and unary operators accepted.
const MAX_DEPTH: u32 = 64;
/// Deepest chain of parameter lookups (`A = B + 1`, `B = C * 2`, ...).
pub(crate) const MAX_LOOKUP_DEPTH: u32 = 16;
/// A name lookup for [`eval_int`], boxed so nested lookups can be built per depth.
pub(crate) type BoxedLookup<'a> = Box<dyn Fn(&str) -> Option<i64> + 'a>;

/// Evaluate `text`, looking names up with `lookup`. Names are compared as given, so a
/// VHDL caller passes a lookup that ignores case.
pub(crate) fn eval_int(text: &str, lookup: &dyn Fn(&str) -> Option<i64>) -> Option<i64> {
    let tokens = tokenize(text)?;
    let mut parser = Parser {
        tokens: &tokens,
        pos: 0,
        lookup,
    };
    let value = parser.expr(0)?;
    (parser.pos == tokens.len()).then_some(value)
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(i64),
    Name(String),
    Op(&'static str),
}

fn tokenize(text: &str) -> Option<Vec<Tok>> {
    const OPS: [&str; 11] = ["**", "<<", ">>", "+", "-", "*", "/", "%", "(", ")", ","];
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b.is_ascii_digit() || b == b'\'' {
            let start = i;
            while bytes
                .get(i)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'\'')
            {
                i += 1;
            }
            out.push(Tok::Num(parse_number(text.get(start..i)?)?));
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' || b == b'$' || b == b'`' {
            let start = i;
            i += 1;
            while bytes
                .get(i)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'$')
            {
                i += 1;
            }
            let name = text.get(start..i)?.trim_start_matches('`');
            out.push(Tok::Name(name.to_owned()));
            continue;
        }
        let rest = text.get(i..)?;
        let op = OPS.iter().find(|op| rest.starts_with(**op))?;
        out.push(Tok::Op(op));
        i += op.len();
    }
    Some(out)
}

/// A decimal integer or a Verilog based literal (`8'd255`, `'hff`, `4'b1010`).
fn parse_number(text: &str) -> Option<i64> {
    let clean: String = text.chars().filter(|c| *c != '_').collect();
    let Some((_, based)) = clean.split_once('\'') else {
        return clean.parse().ok();
    };
    let based = based.trim_start_matches(['s', 'S']);
    let mut chars = based.chars();
    let radix = match chars.next()?.to_ascii_lowercase() {
        'd' => 10,
        'h' => 16,
        'b' => 2,
        'o' => 8,
        _ => return None,
    };
    i64::from_str_radix(chars.as_str(), radix).ok()
}

struct Parser<'a> {
    tokens: &'a [Tok],
    pos: usize,
    lookup: &'a dyn Fn(&str) -> Option<i64>,
}

impl Parser<'_> {
    fn peek_op(&self) -> Option<&'static str> {
        match self.tokens.get(self.pos) {
            Some(Tok::Op(op)) => Some(op),
            _ => None,
        }
    }

    fn eat(&mut self, op: &str) -> bool {
        if self.peek_op() == Some(op) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// Lowest precedence: shifts.
    fn expr(&mut self, depth: u32) -> Option<i64> {
        let mut value = self.sum(depth)?;
        loop {
            if self.eat("<<") {
                let rhs = u32::try_from(self.sum(depth)?).ok()?;
                value = value.checked_shl(rhs)?;
            } else if self.eat(">>") {
                let rhs = u32::try_from(self.sum(depth)?).ok()?;
                value = value.checked_shr(rhs)?;
            } else {
                return Some(value);
            }
        }
    }

    fn sum(&mut self, depth: u32) -> Option<i64> {
        let mut value = self.product(depth)?;
        loop {
            if self.eat("+") {
                value = value.checked_add(self.product(depth)?)?;
            } else if self.eat("-") {
                value = value.checked_sub(self.product(depth)?)?;
            } else {
                return Some(value);
            }
        }
    }

    fn product(&mut self, depth: u32) -> Option<i64> {
        let mut value = self.power(depth)?;
        loop {
            if self.eat("*") {
                value = value.checked_mul(self.power(depth)?)?;
            } else if self.eat("/") {
                value = value.checked_div(self.power(depth)?)?;
            } else if self.eat("%") {
                value = value.checked_rem(self.power(depth)?)?;
            } else {
                return Some(value);
            }
        }
    }

    fn power(&mut self, depth: u32) -> Option<i64> {
        let base = self.unary(depth)?;
        if self.eat("**") {
            let exp = u32::try_from(self.power(depth.checked_add(1)?)?).ok()?;
            return base.checked_pow(exp);
        }
        Some(base)
    }

    fn unary(&mut self, depth: u32) -> Option<i64> {
        if depth > MAX_DEPTH {
            return None;
        }
        if self.eat("-") {
            return self.unary(depth + 1)?.checked_neg();
        }
        if self.eat("+") {
            return self.unary(depth + 1);
        }
        if self.eat("(") {
            let value = self.expr(depth + 1)?;
            return self.eat(")").then_some(value);
        }
        match self.tokens.get(self.pos)?.clone() {
            Tok::Num(n) => {
                self.pos += 1;
                Some(n)
            }
            Tok::Name(name) => {
                self.pos += 1;
                if name.eq_ignore_ascii_case("$clog2") {
                    if !self.eat("(") {
                        return None;
                    }
                    let arg = self.expr(depth + 1)?;
                    if !self.eat(")") {
                        return None;
                    }
                    return Some(clog2(arg));
                }
                (self.lookup)(&name)
            }
            Tok::Op(_) => None,
        }
    }
}

/// Ceiling of the base-2 logarithm, as Verilog's `$clog2` defines it (`$clog2(1) == 0`).
fn clog2(value: i64) -> i64 {
    if value <= 1 {
        return 0;
    }
    let bits = 64 - (value - 1).leading_zeros();
    i64::from(bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_widths_with_parameters_and_rejects_hostile_input() {
        let lookup = |name: &str| match name {
            "WIDTH" => Some(8),
            "DEPTH" => Some(10),
            _ => None,
        };
        assert_eq!(eval_int("WIDTH-1", &lookup), Some(7));
        assert_eq!(eval_int("2**3 - 1", &lookup), Some(7));
        assert_eq!(eval_int("$clog2(DEPTH)-1", &lookup), Some(3));
        assert_eq!(eval_int("8'hff >> 4", &lookup), Some(15));
        assert_eq!(eval_int("UNKNOWN-1", &lookup), None);
        assert_eq!(eval_int(&"(".repeat(10_000), &lookup), None);
        assert_eq!(eval_int("1/0", &lookup), None);
    }
}
