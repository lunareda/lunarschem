// SPDX-License-Identifier: GPL-3.0-or-later
//! Precedence-climbing evaluator, Tcl math builtins, and unit tests for `expr`.

use crate::{ScriptError, ScriptLimits};

use super::expr::{ExprValue, Token, parse_bool_keyword, parse_numeric_str};

pub(super) fn evaluate_tokens<F>(
    tokens: &[Token],
    limits: &ScriptLimits,
    resolve_var: &mut F,
) -> Result<ExprValue, ScriptError>
where
    F: FnMut(&str, Option<&str>) -> Option<String>,
{
    let mut parser = Parser {
        tokens,
        pos: 0,
        limits,
        depth: 0,
    };
    let val = parser.parse_ternary(true, resolve_var)?;
    if parser.pos < parser.tokens.len() {
        return Err(ScriptError::Eval(format!(
            "unexpected token {:?} in expression",
            parser.tokens.get(parser.pos)
        )));
    }
    Ok(val)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    limits: &'a ScriptLimits,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn advance(&mut self) -> Option<&Token> {
        let tok = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(tok)
    }

    fn enter(&mut self) -> Result<(), ScriptError> {
        self.depth += 1;
        if self.depth > self.limits.max_nesting_depth {
            return Err(ScriptError::LimitExceeded(
                "expression nesting exceeds max_nesting_depth",
            ));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn parse_ternary<F>(&mut self, eval: bool, rv: &mut F) -> Result<ExprValue, ScriptError>
    where
        F: FnMut(&str, Option<&str>) -> Option<String>,
    {
        self.enter()?;
        let res = (|| {
            let cond = self.parse_or(eval, rv)?;
            if matches!(self.peek(), Some(Token::Question)) {
                self.advance();
                let take_then = if eval { cond.as_bool()? } else { false };
                let then_val = self.parse_ternary(eval && take_then, rv)?;
                if !matches!(self.advance(), Some(Token::Colon)) {
                    return Err(ScriptError::Eval("expected ':' in ternary '?:'".into()));
                }
                let else_val = self.parse_ternary(eval && !take_then, rv)?;
                Ok(if take_then { then_val } else { else_val })
            } else {
                Ok(cond)
            }
        })();
        self.leave();
        res
    }

    fn parse_or<F>(&mut self, eval: bool, rv: &mut F) -> Result<ExprValue, ScriptError>
    where
        F: FnMut(&str, Option<&str>) -> Option<String>,
    {
        let mut lhs = self.parse_and(eval, rv)?;
        while matches!(self.peek(), Some(Token::PipePipe)) {
            self.advance();
            let lhs_true = if eval { lhs.as_bool()? } else { false };
            let rhs = self.parse_and(eval && !lhs_true, rv)?;
            if eval {
                let res = lhs_true || rhs.as_bool()?;
                lhs = ExprValue::Int(i64::from(res));
            }
        }
        Ok(lhs)
    }

    fn parse_and<F>(&mut self, eval: bool, rv: &mut F) -> Result<ExprValue, ScriptError>
    where
        F: FnMut(&str, Option<&str>) -> Option<String>,
    {
        let mut lhs = self.parse_bitor(eval, rv)?;
        while matches!(self.peek(), Some(Token::AmpAmp)) {
            self.advance();
            let lhs_true = if eval { lhs.as_bool()? } else { false };
            let rhs = self.parse_bitor(eval && lhs_true, rv)?;
            if eval {
                let res = lhs_true && rhs.as_bool()?;
                lhs = ExprValue::Int(i64::from(res));
            }
        }
        Ok(lhs)
    }

    fn parse_bitor<F>(&mut self, eval: bool, rv: &mut F) -> Result<ExprValue, ScriptError>
    where
        F: FnMut(&str, Option<&str>) -> Option<String>,
    {
        let mut lhs = self.parse_bitxor(eval, rv)?;
        while matches!(self.peek(), Some(Token::Pipe)) {
            self.advance();
            let rhs = self.parse_bitxor(eval, rv)?;
            if eval {
                lhs = ExprValue::Int(lhs.as_i64()? | rhs.as_i64()?);
            }
        }
        Ok(lhs)
    }

    fn parse_bitxor<F>(&mut self, eval: bool, rv: &mut F) -> Result<ExprValue, ScriptError>
    where
        F: FnMut(&str, Option<&str>) -> Option<String>,
    {
        let mut lhs = self.parse_bitand(eval, rv)?;
        while matches!(self.peek(), Some(Token::Caret)) {
            self.advance();
            let rhs = self.parse_bitand(eval, rv)?;
            if eval {
                lhs = ExprValue::Int(lhs.as_i64()? ^ rhs.as_i64()?);
            }
        }
        Ok(lhs)
    }

    fn parse_bitand<F>(&mut self, eval: bool, rv: &mut F) -> Result<ExprValue, ScriptError>
    where
        F: FnMut(&str, Option<&str>) -> Option<String>,
    {
        let mut lhs = self.parse_eq(eval, rv)?;
        while matches!(self.peek(), Some(Token::Amp)) {
            self.advance();
            let rhs = self.parse_eq(eval, rv)?;
            if eval {
                lhs = ExprValue::Int(lhs.as_i64()? & rhs.as_i64()?);
            }
        }
        Ok(lhs)
    }

    fn parse_eq<F>(&mut self, eval: bool, rv: &mut F) -> Result<ExprValue, ScriptError>
    where
        F: FnMut(&str, Option<&str>) -> Option<String>,
    {
        let mut lhs = self.parse_rel(eval, rv)?;
        while let Some(op @ (Token::EqEq | Token::BangEq | Token::EqStr | Token::NeStr)) =
            self.peek().cloned()
        {
            self.advance();
            let rhs = self.parse_rel(eval, rv)?;
            if eval {
                let eq = match op {
                    Token::EqStr | Token::NeStr => lhs.to_tcl_string() == rhs.to_tcl_string(),
                    Token::EqEq | Token::BangEq => {
                        compare_scalars(&lhs, &rhs)? == std::cmp::Ordering::Equal
                    }
                    _ => false,
                };
                let result = if matches!(op, Token::BangEq | Token::NeStr) {
                    !eq
                } else {
                    eq
                };
                lhs = ExprValue::Int(i64::from(result));
            }
        }
        Ok(lhs)
    }

    fn parse_rel<F>(&mut self, eval: bool, rv: &mut F) -> Result<ExprValue, ScriptError>
    where
        F: FnMut(&str, Option<&str>) -> Option<String>,
    {
        let mut lhs = self.parse_shift(eval, rv)?;
        while let Some(op @ (Token::Lt | Token::Le | Token::Gt | Token::Ge)) = self.peek().cloned()
        {
            self.advance();
            let rhs = self.parse_shift(eval, rv)?;
            if eval {
                let ord = compare_scalars(&lhs, &rhs)?;
                let b = match op {
                    Token::Lt => ord.is_lt(),
                    Token::Le => ord.is_le(),
                    Token::Gt => ord.is_gt(),
                    Token::Ge => ord.is_ge(),
                    _ => false,
                };
                lhs = ExprValue::Int(i64::from(b));
            }
        }
        Ok(lhs)
    }

    fn parse_shift<F>(&mut self, eval: bool, rv: &mut F) -> Result<ExprValue, ScriptError>
    where
        F: FnMut(&str, Option<&str>) -> Option<String>,
    {
        let mut lhs = self.parse_add(eval, rv)?;
        while let Some(op @ (Token::Shl | Token::Shr)) = self.peek().cloned() {
            self.advance();
            let rhs = self.parse_add(eval, rv)?;
            if eval {
                let a = lhs.as_i64()?;
                let shift = rhs.as_i64()?;
                if !(0..64).contains(&shift) {
                    return Err(ScriptError::Eval(format!(
                        "shift count {shift} out of range 0..64"
                    )));
                }
                let s = shift as u32;
                let res = match op {
                    Token::Shl => a.wrapping_shl(s),
                    Token::Shr => a.wrapping_shr(s),
                    _ => a,
                };
                lhs = ExprValue::Int(res);
            }
        }
        Ok(lhs)
    }

    fn parse_add<F>(&mut self, eval: bool, rv: &mut F) -> Result<ExprValue, ScriptError>
    where
        F: FnMut(&str, Option<&str>) -> Option<String>,
    {
        let mut lhs = self.parse_mul(eval, rv)?;
        while let Some(op @ (Token::Plus | Token::Minus)) = self.peek().cloned() {
            self.advance();
            let rhs = self.parse_mul(eval, rv)?;
            if eval {
                lhs = apply_add_sub(op, &lhs, &rhs)?;
            }
        }
        Ok(lhs)
    }

    fn parse_mul<F>(&mut self, eval: bool, rv: &mut F) -> Result<ExprValue, ScriptError>
    where
        F: FnMut(&str, Option<&str>) -> Option<String>,
    {
        let mut lhs = self.parse_unary(eval, rv)?;
        while let Some(op @ (Token::Star | Token::Slash | Token::Percent)) = self.peek().cloned() {
            self.advance();
            let rhs = self.parse_unary(eval, rv)?;
            if eval {
                lhs = apply_mul_div(op, &lhs, &rhs)?;
            }
        }
        Ok(lhs)
    }

    fn parse_unary<F>(&mut self, eval: bool, rv: &mut F) -> Result<ExprValue, ScriptError>
    where
        F: FnMut(&str, Option<&str>) -> Option<String>,
    {
        match self.peek().cloned() {
            Some(Token::Plus) => {
                self.advance();
                let v = self.parse_unary(eval, rv)?;
                if !eval {
                    return Ok(v);
                }
                coerce_numeric(&v)
            }
            Some(Token::Minus) => {
                self.advance();
                let v = self.parse_unary(eval, rv)?;
                if !eval {
                    return Ok(v);
                }
                match coerce_numeric(&v)? {
                    ExprValue::Int(n) => Ok(n
                        .checked_neg()
                        .map_or_else(|| ExprValue::Float(-(n as f64)), ExprValue::Int)),
                    ExprValue::Float(f) => Ok(ExprValue::Float(-f)),
                    ExprValue::String(_) => Err(ScriptError::Eval("expected numeric value".into())),
                }
            }
            Some(Token::Bang) => {
                self.advance();
                let v = self.parse_unary(eval, rv)?;
                if !eval {
                    return Ok(v);
                }
                Ok(ExprValue::Int(i64::from(!v.as_bool()?)))
            }
            Some(Token::Tilde) => {
                self.advance();
                let v = self.parse_unary(eval, rv)?;
                if !eval {
                    return Ok(v);
                }
                Ok(ExprValue::Int(!v.as_i64()?))
            }
            _ => self.parse_power(eval, rv),
        }
    }

    fn parse_power<F>(&mut self, eval: bool, rv: &mut F) -> Result<ExprValue, ScriptError>
    where
        F: FnMut(&str, Option<&str>) -> Option<String>,
    {
        let base = self.parse_primary(eval, rv)?;
        if matches!(self.peek(), Some(Token::StarStar)) {
            self.advance();
            // Right-associative AND allows `-` in exponent (`2**-3`) while `-2**2 == -(2**2)`.
            let exp = self.parse_unary(eval, rv)?;
            if !eval {
                return Ok(base);
            }
            return apply_pow(&base, &exp);
        }
        Ok(base)
    }

    fn parse_primary<F>(&mut self, eval: bool, rv: &mut F) -> Result<ExprValue, ScriptError>
    where
        F: FnMut(&str, Option<&str>) -> Option<String>,
    {
        let Some(tok) = self.advance().cloned() else {
            return Err(ScriptError::Eval("unexpected end of expression".into()));
        };
        match tok {
            Token::Int(n) => Ok(ExprValue::Int(n)),
            Token::Float(f) => Ok(ExprValue::Float(f)),
            Token::Str(s) => Ok(ExprValue::String(s)),
            Token::Var { name, index } => {
                if !eval {
                    return Ok(ExprValue::Int(0));
                }
                let raw = rv(&name, index.as_deref()).ok_or_else(|| {
                    let display = match &index {
                        Some(idx) => format!("{name}({idx})"),
                        None => name.clone(),
                    };
                    ScriptError::Eval(format!("can't read \"{display}\": no such variable"))
                })?;
                Ok(parse_numeric_str(raw.trim()).unwrap_or(ExprValue::String(raw)))
            }
            Token::LParen => {
                let inner = self.parse_ternary(eval, rv)?;
                if !matches!(self.advance(), Some(Token::RParen)) {
                    return Err(ScriptError::Eval("missing ')' in expression".into()));
                }
                Ok(inner)
            }
            Token::Ident(name) => {
                if matches!(self.peek(), Some(Token::LParen)) {
                    self.advance();
                    let mut args = Vec::new();
                    if !matches!(self.peek(), Some(Token::RParen)) {
                        loop {
                            args.push(self.parse_ternary(eval, rv)?);
                            if matches!(self.peek(), Some(Token::Comma)) {
                                self.advance();
                            } else {
                                break;
                            }
                        }
                    }
                    if !matches!(self.advance(), Some(Token::RParen)) {
                        return Err(ScriptError::Eval(format!(
                            "missing ')' in call to `{name}`"
                        )));
                    }
                    if !eval {
                        return Ok(ExprValue::Int(0));
                    }
                    call_math_fn(&name, &args)
                } else if let Some(b) = parse_bool_keyword(&name) {
                    Ok(ExprValue::Int(i64::from(b)))
                } else {
                    Err(ScriptError::Eval(format!(
                        "invalid bareword \"{name}\" in expression"
                    )))
                }
            }
            other => Err(ScriptError::Eval(format!(
                "unexpected token {other:?} in expression"
            ))),
        }
    }
}

fn coerce_numeric(v: &ExprValue) -> Result<ExprValue, ScriptError> {
    match v {
        ExprValue::Int(n) => Ok(ExprValue::Int(*n)),
        ExprValue::Float(f) => {
            if f.is_finite() {
                Ok(ExprValue::Float(*f))
            } else {
                Err(ScriptError::Eval("non-finite floating-point value".into()))
            }
        }
        ExprValue::String(s) => {
            let t = s.trim();
            if let Some(num) = parse_numeric_str(t) {
                Ok(num)
            } else if let Some(b) = parse_bool_keyword(t) {
                Ok(ExprValue::Int(i64::from(b)))
            } else {
                Err(ScriptError::Eval(format!(
                    "expected numeric value but got \"{s}\""
                )))
            }
        }
    }
}

fn compare_scalars(lhs: &ExprValue, rhs: &ExprValue) -> Result<std::cmp::Ordering, ScriptError> {
    if let (Ok(l), Ok(r)) = (coerce_numeric(lhs), coerce_numeric(rhs)) {
        return match (l, r) {
            (ExprValue::Int(a), ExprValue::Int(b)) => Ok(a.cmp(&b)),
            (a, b) => {
                let fa = a.as_f64()?;
                let fb = b.as_f64()?;
                fa.partial_cmp(&fb)
                    .ok_or_else(|| ScriptError::Eval("cannot compare non-finite floats".into()))
            }
        };
    }
    Ok(lhs.to_tcl_string().cmp(&rhs.to_tcl_string()))
}

fn apply_add_sub(op: Token, lhs: &ExprValue, rhs: &ExprValue) -> Result<ExprValue, ScriptError> {
    match (coerce_numeric(lhs)?, coerce_numeric(rhs)?) {
        (ExprValue::Int(a), ExprValue::Int(b)) => {
            let checked = if matches!(op, Token::Plus) {
                a.checked_add(b)
            } else {
                a.checked_sub(b)
            };
            Ok(checked.map_or_else(
                || {
                    let fa = a as f64;
                    let fb = b as f64;
                    ExprValue::Float(if matches!(op, Token::Plus) {
                        fa + fb
                    } else {
                        fa - fb
                    })
                },
                ExprValue::Int,
            ))
        }
        (a, b) => {
            let fa = a.as_f64()?;
            let fb = b.as_f64()?;
            let out = if matches!(op, Token::Plus) {
                fa + fb
            } else {
                fa - fb
            };
            finite_float(out)
        }
    }
}

fn apply_mul_div(op: Token, lhs: &ExprValue, rhs: &ExprValue) -> Result<ExprValue, ScriptError> {
    if matches!(op, Token::Percent) {
        let a = lhs.as_i64()?;
        let b = rhs.as_i64()?;
        return tcl_int_rem(a, b).map(ExprValue::Int);
    }
    match (coerce_numeric(lhs)?, coerce_numeric(rhs)?) {
        (ExprValue::Int(a), ExprValue::Int(b)) => match op {
            Token::Star => Ok(a
                .checked_mul(b)
                .map_or_else(|| ExprValue::Float((a as f64) * (b as f64)), ExprValue::Int)),
            Token::Slash => tcl_int_div(a, b),
            _ => Err(ScriptError::Eval("invalid operator".into())),
        },
        (a, b) => {
            let fa = a.as_f64()?;
            let fb = b.as_f64()?;
            match op {
                Token::Star => finite_float(fa * fb),
                Token::Slash => {
                    if fb == 0.0 {
                        Err(ScriptError::DivideByZero)
                    } else {
                        finite_float(fa / fb)
                    }
                }
                _ => Err(ScriptError::Eval("invalid operator".into())),
            }
        }
    }
}

/// Tcl integer `/` uses floor division (toward negative infinity).
fn tcl_int_div(a: i64, b: i64) -> Result<ExprValue, ScriptError> {
    if b == 0 {
        return Err(ScriptError::DivideByZero);
    }
    if a == i64::MIN && b == -1 {
        return Ok(ExprValue::Float(-(i64::MIN as f64)));
    }
    let q = a / b;
    let r = a % b;
    let floor_q = if r != 0 && ((r < 0) != (b < 0)) {
        q - 1
    } else {
        q
    };
    Ok(ExprValue::Int(floor_q))
}

fn tcl_int_rem(a: i64, b: i64) -> Result<i64, ScriptError> {
    if b == 0 {
        return Err(ScriptError::DivideByZero);
    }
    if a == i64::MIN && b == -1 {
        return Ok(0);
    }
    let r = a % b;
    Ok(if r != 0 && ((r < 0) != (b < 0)) {
        r + b
    } else {
        r
    })
}

fn apply_pow(base: &ExprValue, exp: &ExprValue) -> Result<ExprValue, ScriptError> {
    match (coerce_numeric(base)?, coerce_numeric(exp)?) {
        (ExprValue::Int(b), ExprValue::Int(e)) if e >= 0 => {
            if let Ok(eu) = u32::try_from(e)
                && let Some(p) = b.checked_pow(eu)
            {
                return Ok(ExprValue::Int(p));
            }
            finite_float((b as f64).powf(e as f64))
        }
        (b, e) => finite_float(b.as_f64()?.powf(e.as_f64()?)),
    }
}

fn finite_float(f: f64) -> Result<ExprValue, ScriptError> {
    if f.is_finite() {
        Ok(ExprValue::Float(if f == 0.0 { 0.0 } else { f }))
    } else {
        Err(ScriptError::Eval(
            "arithmetic overflow or NaN result".into(),
        ))
    }
}

fn check_arity(name: &str, args: &[ExprValue], expected: usize) -> Result<(), ScriptError> {
    if args.len() != expected {
        return Err(ScriptError::Eval(format!(
            "wrong # args for math function `{name}`: expected {expected}, got {}",
            args.len()
        )));
    }
    Ok(())
}

fn call_math_fn(name: &str, args: &[ExprValue]) -> Result<ExprValue, ScriptError> {
    match name {
        "abs" => {
            check_arity(name, args, 1)?;
            match coerce_numeric(&args[0])? {
                ExprValue::Int(n) => Ok(n
                    .checked_abs()
                    .map_or_else(|| ExprValue::Float((n as f64).abs()), ExprValue::Int)),
                ExprValue::Float(f) => finite_float(f.abs()),
                ExprValue::String(_) => Err(ScriptError::Eval("expected numeric argument".into())),
            }
        }
        "int" | "wide" => {
            check_arity(name, args, 1)?;
            match coerce_numeric(&args[0])? {
                ExprValue::Int(n) => Ok(ExprValue::Int(n)),
                ExprValue::Float(f) => {
                    let trunc = f.trunc();
                    if trunc >= i64::MIN as f64 && trunc <= i64::MAX as f64 {
                        Ok(ExprValue::Int(trunc as i64))
                    } else {
                        Err(ScriptError::Eval("float out of integer range".into()))
                    }
                }
                ExprValue::String(_) => Err(ScriptError::Eval("expected numeric argument".into())),
            }
        }
        "double" => {
            check_arity(name, args, 1)?;
            finite_float(args[0].as_f64()?)
        }
        "bool" => {
            check_arity(name, args, 1)?;
            Ok(ExprValue::Int(i64::from(args[0].as_bool()?)))
        }
        "isnan" => {
            check_arity(name, args, 1)?;
            let is_nan = matches!(args.first(), Some(ExprValue::Float(f)) if f.is_nan());
            Ok(ExprValue::Int(i64::from(is_nan)))
        }
        "isinf" => {
            check_arity(name, args, 1)?;
            let is_inf = matches!(args.first(), Some(ExprValue::Float(f)) if f.is_infinite());
            Ok(ExprValue::Int(i64::from(is_inf)))
        }
        "floor" => unary_float(name, args, f64::floor),
        "ceil" => unary_float(name, args, f64::ceil),
        "round" => {
            check_arity(name, args, 1)?;
            match coerce_numeric(&args[0])? {
                ExprValue::Int(n) => Ok(ExprValue::Int(n)),
                ExprValue::Float(f) => {
                    let r = f.round();
                    if r >= i64::MIN as f64 && r <= i64::MAX as f64 {
                        Ok(ExprValue::Int(r as i64))
                    } else {
                        finite_float(r)
                    }
                }
                ExprValue::String(_) => Err(ScriptError::Eval("expected numeric argument".into())),
            }
        }
        "sqrt" => unary_float(name, args, f64::sqrt),
        "exp" => unary_float(name, args, f64::exp),
        "log" => unary_float(name, args, f64::ln),
        "log10" => unary_float(name, args, f64::log10),
        "sin" => unary_float(name, args, f64::sin),
        "cos" => unary_float(name, args, f64::cos),
        "tan" => unary_float(name, args, f64::tan),
        "asin" => unary_float(name, args, f64::asin),
        "acos" => unary_float(name, args, f64::acos),
        "atan" => unary_float(name, args, f64::atan),
        "sinh" => unary_float(name, args, f64::sinh),
        "cosh" => unary_float(name, args, f64::cosh),
        "tanh" => unary_float(name, args, f64::tanh),
        "pow" => {
            check_arity(name, args, 2)?;
            apply_pow(&args[0], &args[1])
        }
        "atan2" => {
            check_arity(name, args, 2)?;
            finite_float(args[0].as_f64()?.atan2(args[1].as_f64()?))
        }
        "hypot" => {
            check_arity(name, args, 2)?;
            finite_float(args[0].as_f64()?.hypot(args[1].as_f64()?))
        }
        "fmod" => {
            check_arity(name, args, 2)?;
            let b = args[1].as_f64()?;
            if b == 0.0 {
                Err(ScriptError::DivideByZero)
            } else {
                finite_float(args[0].as_f64()? % b)
            }
        }
        "min" | "max" => {
            if args.is_empty() {
                return Err(ScriptError::Eval(format!(
                    "`{name}` requires at least one argument"
                )));
            }
            let mut best = coerce_numeric(&args[0])?;
            for arg in &args[1..] {
                let candidate = coerce_numeric(arg)?;
                let ord = compare_scalars(&candidate, &best)?;
                let take = if name == "min" {
                    ord.is_lt()
                } else {
                    ord.is_gt()
                };
                if take {
                    best = candidate;
                }
            }
            Ok(best)
        }
        _ => Err(ScriptError::Eval(format!("unknown math function `{name}`"))),
    }
}

fn unary_float(
    name: &str,
    args: &[ExprValue],
    f: fn(f64) -> f64,
) -> Result<ExprValue, ScriptError> {
    check_arity(name, args, 1)?;
    finite_float(f(args[0].as_f64()?))
}

#[cfg(test)]
mod tests {
    use super::super::expr::{ExprValue, eval_expr, eval_expr_with_vars};
    use crate::{ScriptError, ScriptLimits};

    #[test]
    fn evaluates_sky130_and_ihp_geometry_expressions() {
        // Sky130 MOSFET ad/pd formulas with nf=1, W=1
        assert_eq!(
            eval_expr("int((1 + 1)/2) * 1 / 1 * 0.29"),
            Ok(ExprValue::Float(0.29))
        );
        assert_eq!(
            eval_expr("2 * int((1 + 1)/2) * (1 / 1 + 0.29)"),
            Ok(ExprValue::Float(2.58))
        );
        // IHP parallel sheet/contact resistance style math
        let Ok(val_res) = eval_expr("1.0 / (1.0 / (9.8e-10 / (2 * 5)) + 1.0 / 120.0)") else {
            assert!(eval_expr("1.0 / (1.0 / (9.8e-10 / (2 * 5)) + 1.0 / 120.0)").is_ok());
            return;
        };
        let Ok(val) = val_res.as_f64() else {
            assert!(val_res.as_f64().is_ok());
            return;
        };
        assert!(val > 0.0 && val.is_finite());
    }

    #[test]
    fn honors_tcl_operator_precedence_and_short_circuiting() {
        assert_eq!(eval_expr("-2 ** 2"), Ok(ExprValue::Int(-4)));
        assert_eq!(eval_expr("2 ** 3 ** 2"), Ok(ExprValue::Int(512)));
        assert_eq!(eval_expr("1 + 2 * 3 << 1"), Ok(ExprValue::Int(14)));
        assert_eq!(eval_expr("-3 / 2"), Ok(ExprValue::Int(-2)));
        assert_eq!(eval_expr("-3 % 2"), Ok(ExprValue::Int(1)));
        assert_eq!(eval_expr("\"sky130\" eq \"sky130\""), Ok(ExprValue::Int(1)));
        assert_eq!(eval_expr("{abc} ne {def}"), Ok(ExprValue::Int(1)));

        // Short-circuit prevents divide-by-zero and missing variable reads.
        assert_eq!(eval_expr("0 && (1 / 0)"), Ok(ExprValue::Int(0)));
        assert_eq!(eval_expr("1 || (1 / 0)"), Ok(ExprValue::Int(1)));
        assert_eq!(eval_expr("1 ? 42 : $missing_var"), Ok(ExprValue::Int(42)));
    }

    #[test]
    fn resolves_variables_and_enforces_safety_caps() {
        let limits = ScriptLimits::default();
        let res = eval_expr_with_vars("$W * $env(MULT) + ${L}", &limits, &mut |name, idx| match (
            name, idx,
        ) {
            ("W", None) => Some("2.5".into()),
            ("env", Some("MULT")) => Some("4".into()),
            ("L", None) => Some("0.15".into()),
            _ => None,
        });
        let Ok(val) = res else {
            assert!(res.is_ok());
            return;
        };
        let Ok(f) = val.as_f64() else {
            assert!(val.as_f64().is_ok());
            return;
        };
        assert!((f - 10.15).abs() < 1e-12);

        assert!(matches!(eval_expr("1 / 0"), Err(ScriptError::DivideByZero)));

        let tight = ScriptLimits {
            max_nesting_depth: 3,
            max_expr_tokens: 12,
            ..ScriptLimits::default()
        };
        assert!(matches!(
            eval_expr_with_vars("((((1))))", &tight, &mut |_, _| None),
            Err(ScriptError::LimitExceeded(_))
        ));
        assert!(matches!(
            eval_expr_with_vars("1 + 2 + 3 + 4 + 5 + 6 + 7", &tight, &mut |_, _| None),
            Err(ScriptError::LimitExceeded(_))
        ));
    }
}
