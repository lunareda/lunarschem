// SPDX-License-Identifier: GPL-3.0-or-later
//! Stateful Lua macro runner (`eval_lua_macro`) with stackless host-command trampoline.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gc_arena::Collect;
use piccolo::{
    BoxSequence, Callback, CallbackReturn, Closure, Context, Error, Execution, Executor, Fuel,
    IntoValue, Lua, Sequence, SequencePoll, Stack, StashedExecutor, Table, Value,
};
use serde_json::Value as JsonValue;

use crate::host::ScriptHost;
use crate::{ScriptError, ScriptLimits};

use super::convert::{json_to_lua, lua_to_json, lua_value_to_print_string};
use super::{FUEL_SLICE, build_string_map_table, register_common_helpers, run_fuel_only};

const MAX_SCRIPT_COMMANDS: usize = 2048;
const MAX_STDOUT_LINES: usize = 4096;
const MAX_STDOUT_BYTES: usize = 256 * 1024;

const LUNARSCHEM_LUA_PRELUDE: &str = r#"
function lunarschem.add_wire(a, b, opts)
    local p = { a = a, b = b }
    if type(opts) == "table" then
        for k, v in pairs(opts) do
            p[k] = v
        end
    end
    return lunarschem.exec("sch.wire.add", p)
end

function lunarschem.place(symbol, pos, opts)
    local p = { symbol = symbol, pos = pos }
    if type(opts) == "table" then
        for k, v in pairs(opts) do
            p[k] = v
        end
    end
    return lunarschem.exec("sch.instance.place", p)
end

-- Edit the open layout: lunarschem.layout("shape.add", { layer = "68/20", rect = {0, 0, 1, 1} })
function lunarschem.layout(command, params)
    return lunarschem.exec("layout." .. command, params)
end

function lunarschem.set_prop(target, key, value)
    if type(target) == "table" and key == nil then
        return lunarschem.exec("sch.prop.set", target)
    end
    if key == nil or value == nil then
        error("lunarschem.set_prop expects (target, key, value)")
    end
    local resolved = target
    if type(target) == "number" then
        resolved = { kind = "instance", index = math.floor(target) }
    elseif type(target) == "string" then
        local list = lunarschem.exec("doc.instances", {})
        local found = nil
        for _, inst in ipairs(list) do
            if inst.name == target then
                found = inst.index
                break
            end
        end
        if found == nil then
            error("instance `" .. target .. "` not found")
        end
        resolved = { kind = "instance", index = found }
    end
    return lunarschem.exec("sch.prop.set", {
        target = resolved,
        key = tostring(key),
        value = tostring(value),
    })
end

function lunarschem.list_instances()
    return lunarschem.exec("doc.instances", {})
end

function lunarschem.nets()
    return lunarschem.exec("net.list", {})
end

function lunarschem.netlist_spice(opts)
    return lunarschem.exec("netlist.spice", opts or {})
end
"#;

/// Result returned by [`eval_lua_macro`].
#[derive(Debug, Clone, PartialEq)]
pub struct LuaEvalOutput {
    pub result: JsonValue,
    pub stdout: Vec<String>,
}

#[derive(Debug)]
enum HostRequest {
    Exec { id: String, params: JsonValue },
    GetVar { name: String },
}

#[derive(Debug)]
enum BridgeState {
    Idle,
    Pending(HostRequest),
    Response(Result<JsonValue, ScriptError>),
}

#[derive(Debug, Default)]
struct StdoutBuffer {
    lines: Vec<String>,
    total_bytes: usize,
}

impl StdoutBuffer {
    fn push_line(&mut self, line: String) -> Result<(), ScriptError> {
        if self.lines.len() >= MAX_STDOUT_LINES {
            return Err(ScriptError::LimitExceeded(
                "lua script exceeded maximum stdout line count",
            ));
        }
        let next_bytes = self.total_bytes.saturating_add(line.len());
        if next_bytes > MAX_STDOUT_BYTES {
            return Err(ScriptError::LimitExceeded(
                "lua script exceeded maximum stdout byte count",
            ));
        }
        self.total_bytes = next_bytes;
        self.lines.push(line);
        Ok(())
    }
}

#[derive(Collect)]
#[collect(require_static)]
struct WaitHostSeq {
    bridge: Rc<RefCell<BridgeState>>,
}

impl<'gc> Sequence<'gc> for WaitHostSeq {
    fn poll(
        &mut self,
        ctx: Context<'gc>,
        _exec: Execution<'gc, '_>,
        mut stack: Stack<'gc, '_>,
    ) -> Result<SequencePoll<'gc>, Error<'gc>> {
        let mut slot = self
            .bridge
            .try_borrow_mut()
            .map_err(|_| "host bridge lock conflict".into_value(ctx))?;
        let state = std::mem::replace(&mut *slot, BridgeState::Idle);
        match state {
            BridgeState::Response(Ok(val)) => {
                let lua_val =
                    json_to_lua(ctx, &val, 0).map_err(|e| e.to_string().into_value(ctx))?;
                stack.replace(ctx, lua_val);
                Ok(SequencePoll::Return)
            }
            BridgeState::Response(Err(err)) => Err(err.to_string().into_value(ctx).into()),
            BridgeState::Pending(req) => {
                *slot = BridgeState::Pending(req);
                Ok(SequencePoll::Pending)
            }
            BridgeState::Idle => Err("host bridge returned empty response".into_value(ctx).into()),
        }
    }
}

/// Execute a sandboxed Lua macro script with `lunarschem.*` host bindings, `print(...)`,
/// `pdk`, `to_eng`, `from_eng`, and strict fuel + command-count caps.
pub fn eval_lua_macro(
    code: &str,
    pdk_vars: &BTreeMap<String, String>,
    limits: &ScriptLimits,
    host: &mut dyn ScriptHost,
) -> Result<LuaEvalOutput, ScriptError> {
    if code.len() > limits.max_script_bytes {
        return Err(ScriptError::InputTooLarge {
            size: code.len(),
            max: limits.max_script_bytes,
        });
    }

    let bridge = Rc::new(RefCell::new(BridgeState::Idle));
    let stdout_buf = Rc::new(RefCell::new(StdoutBuffer::default()));

    let mut lua = Lua::core();
    let prelude_handle: StashedExecutor = lua.enter(|ctx| {
        register_common_helpers(ctx)?;
        register_print_global(ctx, Rc::clone(&stdout_buf))?;

        let pdk_tbl = build_string_map_table(ctx, pdk_vars, "pdk")?;
        ctx.set_global("pdk", pdk_tbl)
            .map_err(|e| ScriptError::Eval(format!("failed setting `pdk`: {e}")))?;

        register_lunarschem_table(ctx, Rc::clone(&bridge))?;

        let prelude = Closure::load(
            ctx,
            Some("lunarschem_prelude"),
            LUNARSCHEM_LUA_PRELUDE.as_bytes(),
        )
        .map_err(|e| ScriptError::Eval(format!("internal Lua prelude error: {e}")))?;
        Ok::<StashedExecutor, ScriptError>(ctx.stash(Executor::start(ctx, prelude.into(), ())))
    })?;

    run_fuel_only(
        &mut lua,
        &prelude_handle,
        65_536,
        limits.max_lua_memory_bytes,
    )?;
    lua.enter(
        |ctx| match ctx.fetch(&prelude_handle).take_result::<Value<'_>>(ctx) {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(err)) => Err(ScriptError::Eval(format!(
                "internal Lua prelude failed: {}",
                err.into_static()
            ))),
            Err(mode) => Err(ScriptError::Eval(mode.to_string())),
        },
    )?;

    let user_handle: StashedExecutor = lua.enter(|ctx| {
        let closure = Closure::load(ctx, Some("script"), code.as_bytes()).map_err(|e| {
            ScriptError::Syntax {
                line: 1,
                message: e.to_string(),
            }
        })?;
        Ok::<StashedExecutor, ScriptError>(ctx.stash(Executor::start(ctx, closure.into(), ())))
    })?;

    let mut remaining_fuel = i32::try_from(limits.max_eval_steps)
        .unwrap_or(i32::MAX)
        .max(1);
    let mut commands_run = 0usize;

    loop {
        let budget = remaining_fuel.min(FUEL_SLICE);
        let mut fuel = Fuel::with(budget);
        let finished = lua.enter(|ctx| ctx.fetch(&user_handle).step(ctx, &mut fuel));
        if lua.total_memory() > limits.max_lua_memory_bytes {
            return Err(ScriptError::LimitExceeded(
                "lua script exceeded memory limit",
            ));
        }
        let spent = budget.saturating_sub(fuel.remaining()).max(1);
        remaining_fuel = remaining_fuel.saturating_sub(spent);

        let pending = {
            let mut slot = bridge
                .try_borrow_mut()
                .map_err(|_| ScriptError::Eval("host bridge lock conflict".into()))?;
            match std::mem::replace(&mut *slot, BridgeState::Idle) {
                BridgeState::Pending(req) => Some(req),
                other => {
                    *slot = other;
                    None
                }
            }
        };

        if let Some(req) = pending {
            if !finished && remaining_fuel <= 0 {
                return Err(ScriptError::LimitExceeded("lua script exceeded fuel limit"));
            }
            if commands_run >= MAX_SCRIPT_COMMANDS {
                return Err(ScriptError::LimitExceeded(
                    "lua script exceeded maximum host command count",
                ));
            }
            commands_run += 1;

            let resp = match req {
                HostRequest::Exec { id, params } => host.exec_command(&id, &params),
                HostRequest::GetVar { name } => {
                    let val = pdk_vars
                        .get(&name)
                        .cloned()
                        .or_else(|| host.get_setting(&name));
                    Ok(val.map_or(JsonValue::Null, JsonValue::String))
                }
            };

            let mut slot = bridge
                .try_borrow_mut()
                .map_err(|_| ScriptError::Eval("host bridge lock conflict".into()))?;
            *slot = BridgeState::Response(resp);
            continue;
        }

        if finished {
            break;
        }
        if remaining_fuel <= 0 {
            return Err(ScriptError::LimitExceeded("lua script exceeded fuel limit"));
        }
    }

    let result = lua.enter(
        |ctx| match ctx.fetch(&user_handle).take_result::<Value<'_>>(ctx) {
            Ok(Ok(val)) => lua_to_json(val, 0),
            Ok(Err(err)) => Err(ScriptError::Eval(err.into_static().to_string())),
            Err(mode) => Err(ScriptError::Eval(mode.to_string())),
        },
    )?;

    let stdout = stdout_buf
        .try_borrow_mut()
        .map_err(|_| ScriptError::Eval("stdout buffer lock conflict".into()))
        .map(|mut b| std::mem::take(&mut b.lines))?;

    Ok(LuaEvalOutput { result, stdout })
}

fn register_print_global<'gc>(
    ctx: Context<'gc>,
    stdout_buf: Rc<RefCell<StdoutBuffer>>,
) -> Result<(), ScriptError> {
    ctx.set_global(
        "print",
        Callback::from_fn(&ctx, move |ctx, _, mut stack| {
            let mut parts = Vec::with_capacity(stack.len());
            for val in &stack {
                let s =
                    lua_value_to_print_string(val).map_err(|e| e.to_string().into_value(ctx))?;
                parts.push(s);
            }
            stack.clear();
            let line = parts.join("\t");
            let mut out = stdout_buf
                .try_borrow_mut()
                .map_err(|_| "stdout buffer lock conflict".into_value(ctx))?;
            out.push_line(line)
                .map_err(|e| e.to_string().into_value(ctx))?;
            Ok(CallbackReturn::Return)
        }),
    )
    .map_err(|e| ScriptError::Eval(format!("failed setting `print`: {e}")))?;
    Ok(())
}

fn register_lunarschem_table<'gc>(
    ctx: Context<'gc>,
    bridge: Rc<RefCell<BridgeState>>,
) -> Result<(), ScriptError> {
    let lunar_tbl = Table::new(&ctx);

    let exec_bridge = Rc::clone(&bridge);
    lunar_tbl
        .set(
            ctx,
            "exec",
            Callback::from_fn(&ctx, move |ctx, mut exec, mut stack| {
                let cmd_str: piccolo::String<'_> = stack.from_front(ctx)?;
                let cmd_id = std::str::from_utf8(cmd_str.as_bytes())
                    .map_err(|_| "command id must be valid UTF-8".into_value(ctx))?
                    .to_owned();
                let raw_params = stack.pop_front();
                let params = if raw_params.is_nil() {
                    JsonValue::Object(serde_json::Map::new())
                } else {
                    lua_to_json(raw_params, 0).map_err(|e| e.to_string().into_value(ctx))?
                };
                stack.clear();

                {
                    let mut slot = exec_bridge
                        .try_borrow_mut()
                        .map_err(|_| "host bridge lock conflict".into_value(ctx))?;
                    if !matches!(*slot, BridgeState::Idle) {
                        return Err("nested host command call is not allowed"
                            .into_value(ctx)
                            .into());
                    }
                    *slot = BridgeState::Pending(HostRequest::Exec { id: cmd_id, params });
                }
                exec.fuel().interrupt();
                Ok(CallbackReturn::Sequence(BoxSequence::new(
                    &ctx,
                    WaitHostSeq {
                        bridge: Rc::clone(&exec_bridge),
                    },
                )))
            }),
        )
        .map_err(|e| ScriptError::Eval(format!("failed setting `lunarschem.exec`: {e}")))?;

    let var_bridge = Rc::clone(&bridge);
    lunar_tbl
        .set(
            ctx,
            "get_var",
            Callback::from_fn(&ctx, move |ctx, mut exec, mut stack| {
                let name_str: piccolo::String<'_> = stack.from_front(ctx)?;
                let name = std::str::from_utf8(name_str.as_bytes())
                    .map_err(|_| "variable name must be valid UTF-8".into_value(ctx))?
                    .to_owned();
                stack.clear();

                {
                    let mut slot = var_bridge
                        .try_borrow_mut()
                        .map_err(|_| "host bridge lock conflict".into_value(ctx))?;
                    if !matches!(*slot, BridgeState::Idle) {
                        return Err("nested host call is not allowed".into_value(ctx).into());
                    }
                    *slot = BridgeState::Pending(HostRequest::GetVar { name });
                }
                exec.fuel().interrupt();
                Ok(CallbackReturn::Sequence(BoxSequence::new(
                    &ctx,
                    WaitHostSeq {
                        bridge: Rc::clone(&var_bridge),
                    },
                )))
            }),
        )
        .map_err(|e| ScriptError::Eval(format!("failed setting `lunarschem.get_var`: {e}")))?;

    ctx.set_global("lunarschem", lunar_tbl)
        .map_err(|e| ScriptError::Eval(format!("failed setting `lunarschem`: {e}")))?;
    Ok(())
}
