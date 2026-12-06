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

const FERROSCHEM_LUA_PRELUDE: &str = r#"
function ferroschem.add_wire(a, b, opts)
    local p = { a = a, b = b }
    if type(opts) == "table" then
        for k, v in pairs(opts) do
            p[k] = v
        end
    end
    return ferroschem.exec("sch.wire.add", p)
end

function ferroschem.place(symbol, pos, opts)
    local p = { symbol = symbol, pos = pos }
    if type(opts) == "table" then
        for k, v in pairs(opts) do
            p[k] = v
        end
    end
    return ferroschem.exec("sch.instance.place", p)
end

function ferroschem.set_prop(target, key, value)
    if type(target) == "table" and key == nil then
        return ferroschem.exec("sch.prop.set", target)
    end
    if key == nil or value == nil then
        error("ferroschem.set_prop expects (target, key, value)")
    end
    local resolved = target
    if type(target) == "number" then
        resolved = { kind = "instance", index = math.floor(target) }
    elseif type(target) == "string" then
        local list = ferroschem.exec("doc.instances", {})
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
    return ferroschem.exec("sch.prop.set", {
        target = resolved,
        key = tostring(key),
        value = tostring(value),
    })
end

function ferroschem.list_instances()
    return ferroschem.exec("doc.instances", {})
end

function ferroschem.nets()
    return ferroschem.exec("net.list", {})
end

function ferroschem.netlist_spice(opts)
    return ferroschem.exec("netlist.spice", opts or {})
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

/// Execute a sandboxed Lua macro script with `ferroschem.*` host bindings, `print(...)`,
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

        register_ferroschem_table(ctx, Rc::clone(&bridge))?;

        let prelude = Closure::load(
            ctx,
            Some("ferroschem_prelude"),
            FERROSCHEM_LUA_PRELUDE.as_bytes(),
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

fn register_ferroschem_table<'gc>(
    ctx: Context<'gc>,
    bridge: Rc<RefCell<BridgeState>>,
) -> Result<(), ScriptError> {
    let ferro_tbl = Table::new(&ctx);

    let exec_bridge = Rc::clone(&bridge);
    ferro_tbl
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
        .map_err(|e| ScriptError::Eval(format!("failed setting `ferroschem.exec`: {e}")))?;

    let var_bridge = Rc::clone(&bridge);
    ferro_tbl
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
        .map_err(|e| ScriptError::Eval(format!("failed setting `ferroschem.get_var`: {e}")))?;

    ctx.set_global("ferroschem", ferro_tbl)
        .map_err(|e| ScriptError::Eval(format!("failed setting `ferroschem`: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::NoopHost;

    #[test]
    fn enforces_fuel_limit_and_sandbox_isolation() {
        let mut pdk_vars = BTreeMap::new();
        pdk_vars.insert("PDK".into(), "sky130A".into());
        let limits = ScriptLimits {
            max_eval_steps: 2_000,
            ..Default::default()
        };
        let mut host = NoopHost;

        let loop_res = eval_lua_macro("while true do end", &pdk_vars, &limits, &mut host);
        assert!(matches!(loop_res, Err(ScriptError::LimitExceeded(_))));

        let sandbox_res = eval_lua_macro(
            "return { io = type(io), os = type(os), dbg = type(debug), loadfile = type(loadfile), dofile = type(dofile) }",
            &pdk_vars,
            &limits,
            &mut host,
        );
        assert_eq!(
            sandbox_res.map(|o| o.result),
            Ok(serde_json::json!({
                "io": "nil",
                "os": "nil",
                "dbg": "nil",
                "loadfile": "nil",
                "dofile": "nil",
            }))
        );
    }

    #[test]
    fn converts_json_tables_and_rejects_cycles() {
        let pdk_vars = BTreeMap::new();
        let limits = ScriptLimits::default();
        let mut host = NoopHost;

        let ok_res = eval_lua_macro(
            r#"return { arr = {10, 20, 30}, empty = {}, obj = { a = true, b = "hi" } }"#,
            &pdk_vars,
            &limits,
            &mut host,
        );
        assert_eq!(
            ok_res.map(|o| o.result),
            Ok(serde_json::json!({
                "arr": [10, 20, 30],
                "empty": {},
                "obj": { "a": true, "b": "hi" }
            }))
        );

        let cyc_res = eval_lua_macro(
            "local t = {}; t.self = t; return t",
            &pdk_vars,
            &limits,
            &mut host,
        );
        assert!(matches!(cyc_res, Err(ScriptError::Eval(_))));
    }

    #[test]
    fn macro_trampoline_calls_host_commands_supports_pcall_and_captures_print() {
        struct MockHost {
            calls: Vec<(String, JsonValue)>,
        }
        impl ScriptHost for MockHost {
            fn get_setting(&self, key: &str) -> Option<String> {
                (key == "sim_sch_path").then(|| "x1.".to_owned())
            }
            fn exec_command(
                &mut self,
                command_id: &str,
                params: &JsonValue,
            ) -> Result<JsonValue, ScriptError> {
                self.calls.push((command_id.to_owned(), params.clone()));
                match command_id {
                    "sch.wire.add" => Ok(serde_json::json!({ "added": 1 })),
                    "sch.instance.place" => Ok(serde_json::json!({ "index": 0, "name": "R1" })),
                    "doc.instances" => Ok(serde_json::json!([
                        { "index": 0, "name": "R1", "symbol": "res.fsym" }
                    ])),
                    "sch.prop.set" => Ok(serde_json::json!({ "ok": true })),
                    "net.list" => Ok(serde_json::json!({ "nets": [] })),
                    "fail.cmd" => Err(ScriptError::Eval("simulated host failure".into())),
                    _ => Err(ScriptError::Eval(format!("unexpected cmd {command_id}"))),
                }
            }
        }

        let mut pdk_vars = BTreeMap::new();
        pdk_vars.insert("SKYWATER_MODELS".into(), "/pdks/sky130A".into());
        let mut host = MockHost { calls: Vec::new() };
        let limits = ScriptLimits::default();

        let code = r#"
            print("models", ferroschem.get_var("SKYWATER_MODELS"), ferroschem.get_var("sim_sch_path"))
            local w = ferroschem.add_wire({0, 0}, {40, 0}, { lab = "IN" })
            local inst = ferroschem.place("res.fsym", {40, 20}, { props = { value = "1k" } })
            ferroschem.set_prop("R1", "value", to_eng(2000))
            local ok, err = pcall(function()
                return ferroschem.exec("fail.cmd", {})
            end)
            return {
                wire_added = w.added,
                placed = inst.name,
                pcall_ok = ok,
                pcall_err = err,
                nets_count = #ferroschem.nets().nets,
            }
        "#;

        let out = eval_lua_macro(code, &pdk_vars, &limits, &mut host);
        let Ok(out) = out else {
            assert!(out.is_ok(), "unexpected error: {out:?}");
            return;
        };
        assert_eq!(out.stdout, vec!["models\t/pdks/sky130A\tx1."]);
        assert_eq!(out.result["wire_added"], 1);
        assert_eq!(out.result["placed"], "R1");
        assert_eq!(out.result["pcall_ok"], false);
        assert!(
            out.result["pcall_err"]
                .as_str()
                .is_some_and(|s| s.contains("simulated host failure"))
        );
        assert_eq!(out.result["nets_count"], 0);
        assert_eq!(host.calls.len(), 6);
    }

    #[test]
    fn enforces_memory_dag_and_print_safety_caps() {
        let pdk_vars = BTreeMap::new();
        let limits = ScriptLimits {
            max_lua_memory_bytes: 2 * 1024 * 1024,
            ..Default::default()
        };
        let mut host = NoopHost;

        // String-doubling OOM loop must abort via memory cap without crashing.
        let oom_res = eval_lua_macro(
            r#"local s = "x"; for i = 1, 30 do s = s .. s end; return #s"#,
            &pdk_vars,
            &limits,
            &mut host,
        );
        assert!(matches!(oom_res, Err(ScriptError::LimitExceeded(_))));

        // Shared DAG blowup in lua_to_json must abort via node/byte cap.
        let dag_res = eval_lua_macro(
            r#"local t = {"payload"}; for i = 1, 25 do t = {t, t} end; return t"#,
            &pdk_vars,
            &limits,
            &mut host,
        );
        assert!(matches!(dag_res, Err(ScriptError::LimitExceeded(_))));

        // print() formats tables and non-finite numbers cleanly instead of failing.
        let print_res = eval_lua_macro(
            r#"print({1, 2}, 0/0, 1/0, -1/0); return 1"#,
            &pdk_vars,
            &limits,
            &mut host,
        );
        assert_eq!(
            print_res.map(|o| o.stdout),
            Ok(vec!["<table>\tnan\tinf\t-inf".to_owned()])
        );
    }
}
