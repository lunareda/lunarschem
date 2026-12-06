// SPDX-License-Identifier: GPL-3.0-or-later
//! Depth- and size-bounded conversion between `piccolo::Value` and `serde_json::Value`.

use std::collections::BTreeMap;

use gc_arena::Gc;
use piccolo::{Context, Table, Value};
use serde_json::{Map, Number, Value as JsonValue};

use crate::ScriptError;
use crate::eng::format_sig_figs;

pub(crate) const MAX_CONVERT_DEPTH: usize = 32;
pub(crate) const MAX_TABLE_ENTRIES: usize = 8192;
pub(crate) const MAX_CONVERT_NODES: usize = 65_536;
pub(crate) const MAX_CONVERT_BYTES: usize = 4 * 1024 * 1024;

struct ConvertBudget {
    remaining_nodes: usize,
    remaining_bytes: usize,
}

impl ConvertBudget {
    fn new() -> Self {
        Self {
            remaining_nodes: MAX_CONVERT_NODES,
            remaining_bytes: MAX_CONVERT_BYTES,
        }
    }

    fn consume(&mut self, bytes: usize, dir: &str) -> Result<(), ScriptError> {
        if self.remaining_nodes == 0 {
            return Err(ScriptError::LimitExceeded(if dir == "lua_to_json" {
                "Lua-to-JSON conversion exceeded max node count"
            } else {
                "JSON-to-Lua conversion exceeded max node count"
            }));
        }
        self.remaining_nodes -= 1;
        if bytes > self.remaining_bytes {
            return Err(ScriptError::LimitExceeded(if dir == "lua_to_json" {
                "Lua-to-JSON conversion exceeded max byte budget"
            } else {
                "JSON-to-Lua conversion exceeded max byte budget"
            }));
        }
        self.remaining_bytes -= bytes;
        Ok(())
    }
}

/// Format a Lua value for `print(...)` output (`nil` renders as `"nil"`).
pub(crate) fn lua_value_to_print_string(val: Value<'_>) -> Result<String, ScriptError> {
    match val {
        Value::Nil => Ok("nil".to_owned()),
        Value::Number(f) if !f.is_finite() => {
            if f.is_nan() {
                Ok("nan".to_owned())
            } else if f.is_sign_negative() {
                Ok("-inf".to_owned())
            } else {
                Ok("inf".to_owned())
            }
        }
        Value::Table(_) => Ok("<table>".to_owned()),
        Value::Function(_) => Ok("<function>".to_owned()),
        Value::Thread(_) => Ok("<thread>".to_owned()),
        Value::UserData(_) => Ok("<userdata>".to_owned()),
        other => lua_value_to_inline_string(other),
    }
}

/// Format a Lua value as a schematic/netlist attribute string (`nil` renders as `""`).
pub(crate) fn lua_value_to_inline_string(val: Value<'_>) -> Result<String, ScriptError> {
    match val {
        Value::Nil => Ok(String::new()),
        Value::Boolean(b) => Ok(if b { "true" } else { "false" }.to_owned()),
        Value::Integer(i) => Ok(i.to_string()),
        Value::Number(f) => {
            if !f.is_finite() {
                return Err(ScriptError::Eval(
                    "non-finite Lua number (NaN/Inf) in expression result".into(),
                ));
            }
            if f == 0.0 {
                return Ok("0".to_owned());
            }
            Ok(format_sig_figs(f, 12))
        }
        Value::String(s) => std::str::from_utf8(s.as_bytes())
            .map(str::to_owned)
            .map_err(|_| ScriptError::Eval("Lua string is not valid UTF-8".into())),
        Value::Table(_) => Err(ScriptError::Eval(
            "inline lua(...) expression must return a scalar, not a table".into(),
        )),
        Value::Function(_) | Value::Thread(_) | Value::UserData(_) => Err(ScriptError::Eval(
            format!("inline lua(...) cannot format `{}`", val.type_name()),
        )),
    }
}

/// Convert a `piccolo::Value` into `serde_json::Value` with depth, entry-count, node, byte, and cycle guards.
pub(crate) fn lua_to_json(val: Value<'_>, depth: usize) -> Result<JsonValue, ScriptError> {
    let mut ancestors = Vec::new();
    let mut budget = ConvertBudget::new();
    lua_to_json_inner(val, depth, &mut ancestors, &mut budget)
}

fn lua_to_json_inner(
    val: Value<'_>,
    depth: usize,
    ancestors: &mut Vec<usize>,
    budget: &mut ConvertBudget,
) -> Result<JsonValue, ScriptError> {
    if depth > MAX_CONVERT_DEPTH {
        return Err(ScriptError::LimitExceeded(
            "Lua-to-JSON conversion exceeded max depth",
        ));
    }

    match val {
        Value::Nil => {
            budget.consume(0, "lua_to_json")?;
            Ok(JsonValue::Null)
        }
        Value::Boolean(b) => {
            budget.consume(1, "lua_to_json")?;
            Ok(JsonValue::Bool(b))
        }
        Value::Integer(i) => {
            budget.consume(8, "lua_to_json")?;
            Ok(JsonValue::Number(Number::from(i)))
        }
        Value::Number(f) => {
            if !f.is_finite() {
                return Err(ScriptError::Eval(
                    "non-finite Lua number (NaN/Inf) cannot be converted to JSON".into(),
                ));
            }
            budget.consume(8, "lua_to_json")?;
            let clean = if f == 0.0 { 0.0 } else { f };
            Number::from_f64(clean)
                .map(JsonValue::Number)
                .ok_or_else(|| ScriptError::Eval("invalid finite float for JSON".into()))
        }
        Value::String(s) => {
            let text = std::str::from_utf8(s.as_bytes())
                .map_err(|_| ScriptError::Eval("Lua string is not valid UTF-8".into()))?;
            budget.consume(text.len(), "lua_to_json")?;
            Ok(JsonValue::String(text.to_owned()))
        }
        Value::Table(table) => {
            budget.consume(1, "lua_to_json")?;
            table_to_json(table, depth, ancestors, budget)
        }
        other => Err(ScriptError::Eval(format!(
            "cannot convert Lua `{}` value to JSON",
            other.type_name()
        ))),
    }
}

fn table_to_json(
    table: Table<'_>,
    depth: usize,
    ancestors: &mut Vec<usize>,
    budget: &mut ConvertBudget,
) -> Result<JsonValue, ScriptError> {
    let ptr_id = Gc::as_ptr(table.into_inner()) as usize;
    if ancestors.contains(&ptr_id) {
        return Err(ScriptError::Eval(
            "cyclic Lua table cannot be converted to JSON".into(),
        ));
    }
    ancestors.push(ptr_id);

    let res = table_to_json_entries(table, depth, ancestors, budget);
    ancestors.pop();
    res
}

fn table_to_json_entries(
    table: Table<'_>,
    depth: usize,
    ancestors: &mut Vec<usize>,
    budget: &mut ConvertBudget,
) -> Result<JsonValue, ScriptError> {
    let mut entries = Vec::new();
    for (k, v) in table.iter() {
        if entries.len() >= MAX_TABLE_ENTRIES {
            return Err(ScriptError::LimitExceeded(
                "Lua table exceeds maximum JSON entry count",
            ));
        }
        entries.push((k, v));
    }

    if entries.is_empty() {
        return Ok(JsonValue::Object(Map::new()));
    }

    // Cheap key-only pass to detect dense 1-based integer sequences `{a, b, c}` -> JSON Array.
    let len = entries.len();
    let mut seen_indices = vec![false; len];
    let mut all_dense_indices = true;
    for (k, _) in &entries {
        if let Value::Integer(idx) = k
            && *idx >= 1
            && let Ok(u) = usize::try_from(*idx)
            && u <= len
            && let Some(slot) = seen_indices.get_mut(u - 1)
            && !*slot
        {
            *slot = true;
        } else {
            all_dense_indices = false;
            break;
        }
    }

    if all_dense_indices && seen_indices.iter().all(|&seen| seen) {
        let mut array_slots: BTreeMap<usize, JsonValue> = BTreeMap::new();
        for (k, v) in entries {
            if let Value::Integer(idx) = k
                && let Ok(u) = usize::try_from(idx)
            {
                let converted = lua_to_json_inner(v, depth + 1, ancestors, budget)?;
                array_slots.insert(u, converted);
            }
        }
        return Ok(JsonValue::Array(array_slots.into_values().collect()));
    }

    let mut obj = Map::new();
    for (k, v) in entries {
        let key_str = match k {
            Value::String(s) => std::str::from_utf8(s.as_bytes())
                .map(str::to_owned)
                .map_err(|_| ScriptError::Eval("Lua table key is not valid UTF-8".into()))?,
            Value::Integer(i) => i.to_string(),
            other => {
                return Err(ScriptError::Eval(format!(
                    "JSON object table keys must be strings or integers, got `{}`",
                    other.type_name()
                )));
            }
        };
        budget.consume(key_str.len(), "lua_to_json")?;
        let converted = lua_to_json_inner(v, depth + 1, ancestors, budget)?;
        obj.insert(key_str, converted);
    }

    Ok(JsonValue::Object(obj))
}

/// Convert a `serde_json::Value` into a `piccolo::Value` with depth and size bounds.
pub(crate) fn json_to_lua<'gc>(
    ctx: Context<'gc>,
    val: &JsonValue,
    depth: usize,
) -> Result<Value<'gc>, ScriptError> {
    let mut budget = ConvertBudget::new();
    json_to_lua_inner(ctx, val, depth, &mut budget)
}

fn json_to_lua_inner<'gc>(
    ctx: Context<'gc>,
    val: &JsonValue,
    depth: usize,
    budget: &mut ConvertBudget,
) -> Result<Value<'gc>, ScriptError> {
    if depth > MAX_CONVERT_DEPTH {
        return Err(ScriptError::LimitExceeded(
            "JSON-to-Lua conversion exceeded max depth",
        ));
    }

    match val {
        JsonValue::Null => {
            budget.consume(0, "json_to_lua")?;
            Ok(Value::Nil)
        }
        JsonValue::Bool(b) => {
            budget.consume(1, "json_to_lua")?;
            Ok(Value::Boolean(*b))
        }
        JsonValue::Number(n) => {
            budget.consume(8, "json_to_lua")?;
            if let Some(i) = n.as_i64() {
                Ok(Value::Integer(i))
            } else if let Some(u) = n.as_u64() {
                if let Ok(i) = i64::try_from(u) {
                    Ok(Value::Integer(i))
                } else {
                    Ok(Value::Number(u as f64))
                }
            } else if let Some(f) = n.as_f64() {
                Ok(Value::Number(f))
            } else {
                Err(ScriptError::Eval("unsupported JSON number".into()))
            }
        }
        JsonValue::String(s) => {
            budget.consume(s.len(), "json_to_lua")?;
            Ok(Value::String(ctx.intern(s.as_bytes())))
        }
        JsonValue::Array(items) => {
            if items.len() > MAX_TABLE_ENTRIES {
                return Err(ScriptError::LimitExceeded(
                    "JSON array exceeds maximum Lua table entries",
                ));
            }
            budget.consume(1, "json_to_lua")?;
            let table = Table::new(&ctx);
            for (idx, item) in items.iter().enumerate() {
                let lua_idx = i64::try_from(idx + 1)
                    .map_err(|_| ScriptError::LimitExceeded("array index overflow"))?;
                let lua_item = json_to_lua_inner(ctx, item, depth + 1, budget)?;
                table
                    .set(ctx, lua_idx, lua_item)
                    .map_err(|e| ScriptError::Eval(format!("Lua table set failed: {e}")))?;
            }
            Ok(Value::Table(table))
        }
        JsonValue::Object(map) => {
            if map.len() > MAX_TABLE_ENTRIES {
                return Err(ScriptError::LimitExceeded(
                    "JSON object exceeds maximum Lua table entries",
                ));
            }
            budget.consume(1, "json_to_lua")?;
            let table = Table::new(&ctx);
            for (k, v) in map {
                budget.consume(k.len(), "json_to_lua")?;
                let lua_key = ctx.intern(k.as_bytes());
                let lua_val = json_to_lua_inner(ctx, v, depth + 1, budget)?;
                table
                    .set(ctx, lua_key, lua_val)
                    .map_err(|e| ScriptError::Eval(format!("Lua table set failed: {e}")))?;
            }
            Ok(Value::Table(table))
        }
    }
}
