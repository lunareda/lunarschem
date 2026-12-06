// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust, fuel-bounded, `wasm32`-clean sandboxed Lua 5.4 runtime powered by `piccolo`.
//!
//! Provides two integration surfaces mirroring FerroSchem's Tcl adapter:
//! - [`eval_lua_inline`] / [`expand_lua_spans`] for `lua(...)` attribute & label expressions.
//! - [`eval_lua_macro`] for stateful `ferroschem.*` generator scripts using a safe
//!   stackless [`piccolo::Sequence`] + `Rc<RefCell<...>>` host-command trampoline.

pub mod convert;
pub mod macro_host;

use std::collections::BTreeMap;

use piccolo::{
    Callback, CallbackReturn, Closure, Context, Executor, Fuel, IntoValue, Lua, StashedExecutor,
    Table, Value,
};

use crate::eng::{DEFAULT_EV_PRECISION, format_eng_value, from_eng};
use crate::{ScriptError, ScriptLimits};

use self::convert::lua_value_to_inline_string;
pub use self::macro_host::{LuaEvalOutput, eval_lua_macro};

pub(super) const FUEL_SLICE: i32 = 256;
pub(super) const MAX_INLINE_LUA_SPANS: usize = 64;

/// Read-only circuit context exposed to inline `lua(...)` expressions.
#[derive(Debug, Clone)]
pub struct LuaInlineContext<'a> {
    pub props: BTreeMap<String, String>,
    pub pdk_vars: &'a BTreeMap<String, String>,
    pub schematic_name: Option<&'a str>,
    pub symbol_name: Option<&'a str>,
    pub hier_path: &'a str,
}

/// Return `true` when `input` contains at least one `lua(...)` inline expression span.
#[must_use]
pub fn contains_lua_eval(input: &str) -> bool {
    find_next_lua_span_start(input, 0).is_some()
}

/// Expand all `lua(...)` spans inside `input` while preserving surrounding text verbatim.
pub fn expand_lua_spans(
    input: &str,
    ctx: &LuaInlineContext<'_>,
    limits: &ScriptLimits,
) -> Result<String, ScriptError> {
    if input.len() > limits.max_script_bytes {
        return Err(ScriptError::InputTooLarge {
            size: input.len(),
            max: limits.max_script_bytes,
        });
    }
    if !contains_lua_eval(input) {
        return Ok(input.to_owned());
    }

    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    let mut span_count = 0usize;
    let mut remaining_steps = limits.max_eval_steps;
    while let Some(start) = find_next_lua_span_start(input, cursor) {
        span_count += 1;
        if span_count > MAX_INLINE_LUA_SPANS {
            return Err(ScriptError::LimitExceeded(
                "inline lua(...) span count exceeded limit",
            ));
        }
        out.push_str(input.get(cursor..start).unwrap_or(""));
        let inner_start = start + "lua(".len();
        let inner_end = find_matching_lua_paren(input.get(inner_start..).unwrap_or(""))
            .map(|rel_end| inner_start + rel_end)?;
        let body = input.get(inner_start..inner_end).unwrap_or("");
        let span_limits = ScriptLimits {
            max_eval_steps: remaining_steps.max(1),
            ..*limits
        };
        let (evaluated, spent) = eval_lua_inline_tracked(body, ctx, &span_limits)?;
        remaining_steps = remaining_steps.saturating_sub(spent);
        if out.len().saturating_add(evaluated.len()) > limits.max_script_bytes {
            return Err(ScriptError::LimitExceeded(
                "inline lua(...) output exceeded max_script_bytes",
            ));
        }
        out.push_str(&evaluated);
        cursor = inner_end + 1;
        if remaining_steps == 0 && find_next_lua_span_start(input, cursor).is_some() {
            return Err(ScriptError::LimitExceeded("lua script exceeded fuel limit"));
        }
    }
    let tail = input.get(cursor..).unwrap_or("");
    if out.len().saturating_add(tail.len()) > limits.max_script_bytes {
        return Err(ScriptError::LimitExceeded(
            "inline lua(...) output exceeded max_script_bytes",
        ));
    }
    out.push_str(tail);
    Ok(out)
}

/// Evaluate a single Lua inline expression/chunk `body` (supporting implicit `return`)
/// inside a fresh sandboxed `Lua::core()` VM.
pub fn eval_lua_inline(
    body: &str,
    ctx: &LuaInlineContext<'_>,
    limits: &ScriptLimits,
) -> Result<String, ScriptError> {
    eval_lua_inline_tracked(body, ctx, limits).map(|(s, _)| s)
}

fn eval_lua_inline_tracked(
    body: &str,
    ctx: &LuaInlineContext<'_>,
    limits: &ScriptLimits,
) -> Result<(String, usize), ScriptError> {
    if body.len() > limits.max_script_bytes {
        return Err(ScriptError::InputTooLarge {
            size: body.len(),
            max: limits.max_script_bytes,
        });
    }

    let mut lua = Lua::core();
    let setup_res: Result<StashedExecutor, ScriptError> = lua.enter(|lua_ctx| {
        register_common_helpers(lua_ctx)?;

        let props_tbl = Table::new(&lua_ctx);
        for (k, v) in &ctx.props {
            let key = lua_ctx.intern(k.as_bytes());
            let val = lua_ctx.intern(v.as_bytes());
            props_tbl
                .set(lua_ctx, key, val)
                .map_err(|e| ScriptError::Eval(format!("failed setting props.{k}: {e}")))?;

            if is_safe_lua_shortcut_ident(k) {
                let shortcut_val = parse_prop_shortcut(lua_ctx, v);
                lua_ctx
                    .set_global(key, shortcut_val)
                    .map_err(|e| ScriptError::Eval(format!("failed setting global `{k}`: {e}")))?;
            }
        }
        lua_ctx
            .set_global("props", props_tbl)
            .map_err(|e| ScriptError::Eval(format!("failed setting `props`: {e}")))?;

        let pdk_tbl = build_string_map_table(lua_ctx, ctx.pdk_vars, "pdk")?;
        lua_ctx
            .set_global("pdk", pdk_tbl)
            .map_err(|e| ScriptError::Eval(format!("failed setting `pdk`: {e}")))?;

        let ctx_tbl = Table::new(&lua_ctx);
        ctx_tbl
            .set(
                lua_ctx,
                "hier_path",
                lua_ctx.intern(ctx.hier_path.as_bytes()),
            )
            .map_err(|e| ScriptError::Eval(format!("failed setting `ctx.hier_path`: {e}")))?;
        if let Some(sch) = ctx.schematic_name {
            ctx_tbl
                .set(lua_ctx, "schematic", lua_ctx.intern(sch.as_bytes()))
                .map_err(|e| ScriptError::Eval(format!("failed setting `ctx.schematic`: {e}")))?;
        }
        if let Some(sym) = ctx.symbol_name {
            ctx_tbl
                .set(lua_ctx, "symbol", lua_ctx.intern(sym.as_bytes()))
                .map_err(|e| ScriptError::Eval(format!("failed setting `ctx.symbol`: {e}")))?;
        }
        lua_ctx
            .set_global("ctx", ctx_tbl)
            .map_err(|e| ScriptError::Eval(format!("failed setting `ctx`: {e}")))?;

        let expr_src = format!("return ({body})");
        let closure = match Closure::load(lua_ctx, Some("inline"), expr_src.as_bytes()) {
            Ok(c) => c,
            Err(_) => Closure::load(lua_ctx, Some("inline"), body.as_bytes()).map_err(|e| {
                ScriptError::Syntax {
                    line: 1,
                    message: e.to_string(),
                }
            })?,
        };
        Ok(lua_ctx.stash(Executor::start(lua_ctx, closure.into(), ())))
    });
    let exec_handle = setup_res?;

    let total_spent = run_fuel_only(
        &mut lua,
        &exec_handle,
        limits.max_eval_steps,
        limits.max_lua_memory_bytes,
    )?;

    let text = lua.enter(|lua_ctx| {
        match lua_ctx
            .fetch(&exec_handle)
            .take_result::<Value<'_>>(lua_ctx)
        {
            Ok(Ok(val)) => lua_value_to_inline_string(val),
            Ok(Err(err)) => Err(ScriptError::Eval(err.into_static().to_string())),
            Err(mode) => Err(ScriptError::Eval(mode.to_string())),
        }
    })?;
    Ok((text, total_spent))
}

pub(super) fn run_fuel_only(
    lua: &mut Lua,
    exec_handle: &StashedExecutor,
    max_steps: usize,
    max_memory_bytes: usize,
) -> Result<usize, ScriptError> {
    let mut remaining_fuel = i32::try_from(max_steps).unwrap_or(i32::MAX).max(1);
    let mut total_spent = 0usize;
    loop {
        let budget = remaining_fuel.min(FUEL_SLICE);
        let mut fuel = Fuel::with(budget);
        let finished = lua.enter(|ctx| ctx.fetch(exec_handle).step(ctx, &mut fuel));
        if lua.total_memory() > max_memory_bytes {
            return Err(ScriptError::LimitExceeded(
                "lua script exceeded memory limit",
            ));
        }
        let spent = budget.saturating_sub(fuel.remaining()).max(1);
        total_spent = total_spent.saturating_add(usize::try_from(spent).unwrap_or(0));
        remaining_fuel = remaining_fuel.saturating_sub(spent);
        if finished {
            return Ok(total_spent);
        }
        if remaining_fuel <= 0 {
            return Err(ScriptError::LimitExceeded("lua script exceeded fuel limit"));
        }
    }
}

pub(super) fn register_common_helpers<'gc>(ctx: Context<'gc>) -> Result<(), ScriptError> {
    ctx.set_global(
        "tonumber",
        Callback::from_fn(&ctx, |ctx, _, mut stack| {
            let val = stack.get(0);
            let base = if stack.get(1).is_nil() {
                None
            } else {
                let b = stack
                    .get(1)
                    .to_integer()
                    .ok_or_else(|| "bad argument #2 to 'tonumber'".into_value(ctx))?;
                if !(2..=36).contains(&b) {
                    return Err("base out of range".into_value(ctx).into());
                }
                Some(b as u32)
            };
            stack.clear();
            let parsed = match (val, base) {
                (Value::Integer(i), None) => Value::Integer(i),
                (Value::Number(n), None) => Value::Number(n),
                (Value::String(s), Some(radix)) => std::str::from_utf8(s.as_bytes())
                    .ok()
                    .and_then(|txt| i64::from_str_radix(txt.trim(), radix).ok())
                    .map_or(Value::Nil, Value::Integer),
                (Value::String(s), None) => {
                    if let Ok(txt) = std::str::from_utf8(s.as_bytes()) {
                        let t = txt.trim();
                        if let Ok(i) = t.parse::<i64>() {
                            Value::Integer(i)
                        } else if let Ok(f) = t.parse::<f64>()
                            && f.is_finite()
                        {
                            Value::Number(f)
                        } else {
                            Value::Nil
                        }
                    } else {
                        Value::Nil
                    }
                }
                _ => Value::Nil,
            };
            stack.push_back(parsed);
            Ok(CallbackReturn::Return)
        }),
    )
    .map_err(|e| ScriptError::Eval(format!("failed setting `tonumber`: {e}")))?;

    ctx.set_global(
        "to_eng",
        Callback::from_fn(&ctx, |ctx, _, mut stack| {
            let arg = stack.get(0);
            let prec = if stack.get(1).is_nil() {
                DEFAULT_EV_PRECISION
            } else {
                let p = stack
                    .get(1)
                    .to_integer()
                    .ok_or_else(|| "to_eng precision must be an integer".into_value(ctx))?;
                usize::try_from(p.clamp(1, 15)).unwrap_or(DEFAULT_EV_PRECISION)
            };
            stack.clear();

            let num = match arg {
                Value::Integer(i) => i as f64,
                Value::Number(f) => f,
                Value::String(s) => {
                    let txt = std::str::from_utf8(s.as_bytes())
                        .map_err(|_| "to_eng string must be valid UTF-8".into_value(ctx))?;
                    from_eng(txt).map_err(|e| e.to_string().into_value(ctx))?
                }
                other => {
                    return Err(format!(
                        "to_eng expects number or string, got {}",
                        other.type_name()
                    )
                    .into_value(ctx)
                    .into());
                }
            };
            let formatted = format_eng_value(num, prec);
            stack.push_back(Value::String(ctx.intern(formatted.as_bytes())));
            Ok(CallbackReturn::Return)
        }),
    )
    .map_err(|e| ScriptError::Eval(format!("failed setting `to_eng`: {e}")))?;

    ctx.set_global(
        "from_eng",
        Callback::from_fn(&ctx, |ctx, _, mut stack| {
            let arg = stack.get(0);
            stack.clear();
            let num = match arg {
                Value::Integer(i) => i as f64,
                Value::Number(f) => f,
                Value::String(s) => {
                    let txt = std::str::from_utf8(s.as_bytes())
                        .map_err(|_| "from_eng string must be valid UTF-8".into_value(ctx))?;
                    from_eng(txt).map_err(|e| e.to_string().into_value(ctx))?
                }
                other => {
                    return Err(format!(
                        "from_eng expects string or number, got {}",
                        other.type_name()
                    )
                    .into_value(ctx)
                    .into());
                }
            };
            stack.push_back(Value::Number(num));
            Ok(CallbackReturn::Return)
        }),
    )
    .map_err(|e| ScriptError::Eval(format!("failed setting `from_eng`: {e}")))?;

    Ok(())
}

pub(super) fn build_string_map_table<'gc>(
    ctx: Context<'gc>,
    map: &BTreeMap<String, String>,
    label: &str,
) -> Result<Table<'gc>, ScriptError> {
    let table = Table::new(&ctx);
    for (k, v) in map {
        let key = ctx.intern(k.as_bytes());
        let val = ctx.intern(v.as_bytes());
        table
            .set(ctx, key, val)
            .map_err(|e| ScriptError::Eval(format!("failed setting {label}.{k}: {e}")))?;
    }
    Ok(table)
}

fn parse_prop_shortcut<'gc>(ctx: Context<'gc>, raw: &str) -> Value<'gc> {
    let trimmed = raw.trim();
    if let Ok(i) = trimmed.parse::<i64>() {
        return Value::Integer(i);
    }
    if let Ok(f) = trimmed.parse::<f64>()
        && f.is_finite()
    {
        return Value::Number(f);
    }
    Value::String(ctx.intern(raw.as_bytes()))
}

fn is_safe_lua_shortcut_ident(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return false;
    }
    !matches!(
        name,
        "and"
            | "break"
            | "do"
            | "else"
            | "elseif"
            | "end"
            | "false"
            | "for"
            | "function"
            | "goto"
            | "if"
            | "in"
            | "local"
            | "nil"
            | "not"
            | "or"
            | "repeat"
            | "return"
            | "then"
            | "true"
            | "until"
            | "while"
            | "math"
            | "string"
            | "table"
            | "coroutine"
            | "props"
            | "pdk"
            | "ctx"
            | "to_eng"
            | "from_eng"
            | "tonumber"
            | "tostring"
            | "type"
            | "pairs"
            | "ipairs"
            | "next"
            | "pcall"
            | "error"
            | "assert"
            | "select"
            | "rawget"
            | "rawset"
            | "getmetatable"
            | "setmetatable"
            | "collectgarbage"
            | "print"
            | "ferroschem"
            | "_G"
            | "xpcall"
            | "rawequal"
            | "rawlen"
            | "utf8"
    )
}

fn find_next_lua_span_start(input: &str, from: usize) -> Option<usize> {
    let mut cursor = from;
    while let Some(rel) = input.get(cursor..)?.find("lua(") {
        let abs = cursor + rel;
        let preceded_by_ident = abs > 0
            && input[..abs]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        if !preceded_by_ident {
            return Some(abs);
        }
        cursor = abs + "lua(".len();
    }
    None
}

fn find_matching_lua_paren(after_open: &str) -> Result<usize, ScriptError> {
    let bytes = after_open.as_bytes();
    let mut depth = 1usize;
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'"' | b'\'' => {
                i = skip_lua_quoted_string(bytes, i, b);
                continue;
            }
            b'[' => {
                if let Some(after_long) = skip_lua_long_bracket(bytes, i) {
                    i = after_long;
                    continue;
                }
            }
            b'-' if bytes.get(i + 1) == Some(&b'-') => {
                i += 2;
                if bytes.get(i) == Some(&b'[')
                    && let Some(after_block) = skip_lua_long_bracket(bytes, i)
                {
                    i = after_block;
                    continue;
                }
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(i);
                }
            }
            _ => {}
        }
        i += 1;
    }

    Err(ScriptError::Syntax {
        line: 1,
        message: "unterminated lua(...)".into(),
    })
}

fn skip_lua_quoted_string(bytes: &[u8], start: usize, quote: u8) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = (i + 2).min(bytes.len());
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn skip_lua_long_bracket(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start) != Some(&b'[') {
        return None;
    }
    let mut eq_count = 0usize;
    let mut j = start + 1;
    while bytes.get(j) == Some(&b'=') {
        eq_count += 1;
        j += 1;
    }
    if bytes.get(j) != Some(&b'[') {
        return None;
    }
    let mut i = j + 1;
    while i < bytes.len() {
        if bytes[i] == b']' {
            let mut k = i + 1;
            let mut matched_eq = 0usize;
            while matched_eq < eq_count && bytes.get(k) == Some(&b'=') {
                matched_eq += 1;
                k += 1;
            }
            if matched_eq == eq_count && bytes.get(k) == Some(&b']') {
                return Some(k + 1);
            }
        }
        i += 1;
    }
    Some(bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_multispan_lua_inline_with_shortcuts_tables_and_spice_brackets() {
        let mut pdk_vars = BTreeMap::new();
        pdk_vars.insert("CORNER".into(), "tt".into());

        let mut props = BTreeMap::new();
        props.insert("W".into(), "2.0".into());
        props.insert("L".into(), "0.15".into());
        props.insert("R_STR".into(), "10k".into());
        props.insert("math".into(), "ignored_shadow".into());

        let ctx = LuaInlineContext {
            props,
            pdk_vars: &pdk_vars,
            schematic_name: Some("top.fsch"),
            symbol_name: Some("nfet.fsym"),
            hier_path: "x1.",
        };
        let limits = ScriptLimits::default();

        assert!(contains_lua_eval("W=lua(W * 2)"));
        assert!(!contains_lua_eval("my_lua(1 + 1)"));

        let out = expand_lua_spans(
            "X1 BUS[3:0] W=lua(to_eng(W * 1e-6)) R=lua(to_eng(from_eng(R_STR) * 2)) corner=lua(pdk.CORNER) hi=lua(local a = tonumber(props.W); return a + 3) parens=lua(\"(ok)\")",
            &ctx,
            &limits,
        );
        assert_eq!(
            out,
            Ok("X1 BUS[3:0] W=2u R=20k corner=tt hi=5 parens=(ok)".to_owned())
        );
        // `math` prop did not shadow `math` stdlib:
        assert_eq!(
            expand_lua_spans("sq=lua(math.floor(W * 1.5))", &ctx, &limits),
            Ok("sq=3".to_owned())
        );

        let too_many_spans = "lua(1)".repeat(MAX_INLINE_LUA_SPANS + 1);
        assert!(matches!(
            expand_lua_spans(&too_many_spans, &ctx, &limits),
            Err(ScriptError::LimitExceeded(_))
        ));
    }
}
