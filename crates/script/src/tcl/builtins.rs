// SPDX-License-Identifier: GPL-3.0-or-later
//! Tcl list, string, regexp, virtualized `file`/`info`/`source`, engineering math,
//! and `xschem` command bridge builtins.

use crate::ScriptError;
use crate::host::{ScriptHost, ScriptVfs};

use super::eng::{
    DEFAULT_EV_PRECISION, ev_with_vars, ev0_with_vars, ev7_with_vars, format_sig_figs, from_eng,
    to_eng_with_vars,
};
use super::eval::{TclInterp, glob_match, split_var_spec};
use crate::paths::{is_absolute, join_paths, library_folders, normalize_path, path_dirname};

pub(super) fn dispatch_builtin(
    interp: &mut TclInterp,
    name: &str,
    args: &[String],
    vfs: &dyn ScriptVfs,
    host: &mut dyn ScriptHost,
) -> Result<String, ScriptError> {
    match name {
        "expr" => {
            let joined = args.join(" ");
            Ok(interp.eval_expr_str(&joined, vfs, host)?.to_tcl_string())
        }
        "from_eng" => {
            let Some(arg) = args.first() else {
                return Err(ScriptError::Eval(
                    "wrong # args: should be \"from_eng value\"".into(),
                ));
            };
            Ok(format_sig_figs(from_eng(arg)?, 12))
        }
        "to_eng" => {
            let expr_str = args.join(" ");
            let pr = ev_precision(interp);
            let limits = interp.limits;
            Ok(to_eng_with_vars(&expr_str, pr, &limits, &mut |k, idx| {
                interp.get_var(k, idx, vfs)
            }))
        }
        "ev" => {
            let expr_str = args.join(" ");
            let pr = ev_precision(interp);
            let limits = interp.limits;
            let value = ev_with_vars(&expr_str, pr, &limits, &mut |k, idx| {
                interp.get_var(k, idx, vfs)
            });
            Ok(formula_or_value(value, &expr_str, args))
        }
        "ev7" => {
            let expr_str = args.join(" ");
            let limits = interp.limits;
            let value = ev7_with_vars(&expr_str, &limits, &mut |k, idx| {
                interp.get_var(k, idx, vfs)
            });
            Ok(formula_or_value(value, &expr_str, args))
        }
        "ev0" => {
            let expr_str = args.join(" ");
            let pr = ev_precision(interp);
            let limits = interp.limits;
            Ok(ev0_with_vars(&expr_str, pr, &limits, &mut |k, idx| {
                interp.get_var(k, idx, vfs)
            }))
        }
        "list" => Ok(format_tcl_list(args)),
        "llength" => {
            let list = parse_tcl_list(args.first().map_or("", String::as_str))?;
            Ok(list.len().to_string())
        }
        "lindex" => cmd_lindex(args),
        "lappend" => cmd_lappend(interp, args, vfs),
        "lsearch" => cmd_lsearch(args),
        "lsort" => cmd_lsort(args),
        "lrange" => cmd_lrange(args),
        "lassign" => cmd_lassign(interp, args),
        "split" => cmd_split(args),
        "join" => cmd_join(args, interp.limits.max_var_bytes),
        "concat" => Ok(args
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")),
        "string" => cmd_string(args, interp.limits.max_var_bytes),
        "format" => cmd_format(args),
        "scan" => cmd_scan(interp, args),
        "regexp" => cmd_regexp(interp, args),
        "regsub" => cmd_regsub(interp, args),
        "file" => cmd_file(args, vfs),
        "abs_sym_path" => Ok(cmd_abs_sym_path(interp, args, vfs)),
        "read_data" | "read_data_nonewline" => {
            let path = args.first().map_or("", String::as_str);
            let text = vfs.read_data(path, MAX_DATA_FILE_BYTES)?;
            Ok(if name == "read_data" {
                text
            } else {
                text.strip_suffix('\n').unwrap_or(&text).to_owned()
            })
        }
        "info" => cmd_info(interp, args, vfs),
        "pwd" => Ok(vfs.current_dir()),
        "source" => cmd_source(interp, args, vfs, host),
        "rename" => cmd_rename(interp, args),
        "xschem" => cmd_xschem(interp, args, host),
        "sim_is_ngspice" => cmd_sim_is(interp, "ngspice", vfs),
        "sim_is_xyce" | "sim_is_Xyce" => cmd_sim_is(interp, "xyce", vfs),
        "sim_is_vacask" => cmd_sim_is(interp, "vacask", vfs),
        "write_data" => Ok(String::new()),
        // Ignore Tk/GUI-only widget commands gracefully when `has_x` is unset.
        "menu" | "textwindow" | "tk_messageBox" => Ok(String::new()),
        other => Err(ScriptError::Eval(format!(
            "invalid command name \"{other}\""
        ))),
    }
}

fn cmd_sim_is(
    interp: &TclInterp,
    target: &str,
    vfs: &dyn ScriptVfs,
) -> Result<String, ScriptError> {
    let active = active_spice_simulator(interp, vfs);
    let matches = active.to_ascii_lowercase().contains(target);
    Ok(if matches { "1" } else { "0" }.to_owned())
}

/// The simulator that `sim_is_*` compares with, by name or as its command.
pub(crate) fn active_spice_simulator(interp: &TclInterp, vfs: &dyn ScriptVfs) -> String {
    if let Some(explicit) = interp
        .get_global("lunarschem_spice_simulator")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return explicit.to_owned();
    }
    if let Some(sim_arr) = interp.get_global_array("sim")
        && let Some(idx) = sim_arr.get("spice,default").map(|s| s.trim())
        && let Some(cmd) = sim_arr.get(&format!("spice,{idx},cmd"))
        && !cmd.trim().is_empty()
    {
        return cmd.trim().to_owned();
    }
    if let Some(val) = interp
        .get_var("sim", Some("spice,default"), vfs)
        .and_then(|idx| interp.get_var("sim", Some(&format!("spice,{idx},cmd")), vfs))
        && !val.trim().is_empty()
    {
        return val.trim().to_owned();
    }
    "ngspice".to_owned()
}

fn ev_precision(interp: &TclInterp) -> usize {
    interp
        .get_global("ev_precision")
        .and_then(|s| s.trim().parse::<usize>().ok())
        .map_or(DEFAULT_EV_PRECISION, |p| p.clamp(1, 15))
}

/// Parse a Tcl list string into elements, preserving `{...}` and `"..."` groups.
pub fn parse_tcl_list(input: &str) -> Result<Vec<String>, ScriptError> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < input.len() {
        let rest = input.get(pos..).unwrap_or("");
        let trimmed = rest.trim_start_matches([' ', '\t', '\r', '\n']);
        pos = input.len() - trimmed.len();
        if trimmed.is_empty() {
            break;
        }
        if trimmed.starts_with('{') {
            let mut depth = 0usize;
            let mut escape = false;
            let mut item = String::new();
            let mut end_idx = None;
            for (idx, ch) in trimmed.char_indices() {
                if escape {
                    item.push('\\');
                    item.push(ch);
                    escape = false;
                    continue;
                }
                match ch {
                    '\\' => escape = true,
                    '{' => {
                        depth += 1;
                        if depth > 1 {
                            item.push('{');
                        }
                    }
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end_idx = Some(idx + 1);
                            break;
                        }
                        item.push('}');
                    }
                    _ => item.push(ch),
                }
            }
            let Some(consumed) = end_idx else {
                return Err(ScriptError::Eval("unmatched open brace in list".into()));
            };
            out.push(item);
            pos += consumed;
        } else if trimmed.starts_with('"') {
            let mut escape = false;
            let mut item = String::new();
            let mut end_idx = None;
            for (idx, ch) in trimmed.char_indices().skip(1) {
                if escape {
                    match ch {
                        'n' => item.push('\n'),
                        't' => item.push('\t'),
                        'r' => item.push('\r'),
                        other => item.push(other),
                    }
                    escape = false;
                    continue;
                }
                match ch {
                    '\\' => escape = true,
                    '"' => {
                        end_idx = Some(idx + 1);
                        break;
                    }
                    other => item.push(other),
                }
            }
            let Some(consumed) = end_idx else {
                return Err(ScriptError::Eval("unmatched open quote in list".into()));
            };
            out.push(item);
            pos += consumed;
        } else {
            let mut item = String::new();
            let mut escape = false;
            let mut consumed = trimmed.len();
            for (idx, ch) in trimmed.char_indices() {
                if escape {
                    item.push(ch);
                    escape = false;
                    continue;
                }
                if ch == '\\' {
                    escape = true;
                } else if matches!(ch, ' ' | '\t' | '\r' | '\n') {
                    consumed = idx;
                    break;
                } else {
                    item.push(ch);
                }
            }
            out.push(item);
            pos += consumed;
        }
    }
    Ok(out)
}

/// Format elements into a valid canonical Tcl list string.
#[must_use]
pub fn format_tcl_list(items: &[String]) -> String {
    items
        .iter()
        .map(|item| {
            if item.is_empty() {
                "{}".to_owned()
            } else if item
                .chars()
                .any(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '{' | '}' | '\\' | '"' | '$'))
            {
                format!("{{{item}}}")
            } else {
                item.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn cmd_lindex(args: &[String]) -> Result<String, ScriptError> {
    let Some(list_str) = args.first() else {
        return Err(ScriptError::Eval(
            "wrong # args: should be \"lindex list ?index ...?\"".into(),
        ));
    };
    let mut cur = list_str.clone();
    for idx_spec in &args[1..] {
        let items = parse_tcl_list(&cur)?;
        let Some(pos) = resolve_list_index(idx_spec, items.len())? else {
            return Ok(String::new());
        };
        cur = items.get(pos).cloned().unwrap_or_default();
    }
    Ok(cur)
}

fn cmd_lappend(
    interp: &mut TclInterp,
    args: &[String],
    vfs: &dyn ScriptVfs,
) -> Result<String, ScriptError> {
    let Some(spec) = args.first() else {
        return Err(ScriptError::Eval(
            "wrong # args: should be \"lappend varName ?value ...?\"".into(),
        ));
    };
    let (name, idx) = split_var_spec(spec);
    let mut items = match interp.get_var(name, idx, vfs) {
        Some(existing) if !existing.trim().is_empty() => parse_tcl_list(&existing)?,
        _ => Vec::new(),
    };
    items.extend(args.get(1..).unwrap_or(&[]).iter().cloned());
    let formatted = format_tcl_list(&items);
    interp.try_set_var(name, idx, formatted.clone())?;
    Ok(formatted)
}

fn cmd_lsearch(args: &[String]) -> Result<String, ScriptError> {
    let mut exact = false;
    let mut inline = false;
    let mut all = false;
    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-exact" => exact = true,
            "-glob" => exact = false,
            "-inline" => inline = true,
            "-all" => all = true,
            "--" => {
                i += 1;
                break;
            }
            s if s.starts_with('-') => {}
            _ => break,
        }
        i += 1;
    }
    if i + 2 != args.len() {
        return Err(ScriptError::Eval(
            "wrong # args: should be \"lsearch ?options? list pattern\"".into(),
        ));
    }
    let items = parse_tcl_list(&args[i])?;
    let pat = &args[i + 1];
    let mut matches = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let hit = if exact {
            item == pat
        } else {
            glob_match(pat, item)
        };
        if hit {
            if !all {
                return Ok(if inline {
                    item.clone()
                } else {
                    idx.to_string()
                });
            }
            matches.push(if inline {
                item.clone()
            } else {
                idx.to_string()
            });
        }
    }
    if all {
        Ok(format_tcl_list(&matches))
    } else if inline {
        Ok(String::new())
    } else {
        Ok("-1".into())
    }
}

fn cmd_lsort(args: &[String]) -> Result<String, ScriptError> {
    let mut decreasing = false;
    let mut unique = false;
    let mut list_arg = None;
    for arg in args {
        match arg.as_str() {
            "-decreasing" => decreasing = true,
            "-increasing" => decreasing = false,
            "-unique" => unique = true,
            s if s.starts_with('-') => {}
            _ => list_arg = Some(arg.as_str()),
        }
    }
    let mut items = parse_tcl_list(list_arg.unwrap_or(""))?;
    items.sort();
    if decreasing {
        items.reverse();
    }
    if unique {
        items.dedup();
    }
    Ok(format_tcl_list(&items))
}

fn cmd_lrange(args: &[String]) -> Result<String, ScriptError> {
    if args.len() != 3 {
        return Err(ScriptError::Eval(
            "wrong # args: should be \"lrange list first last\"".into(),
        ));
    }
    let items = parse_tcl_list(&args[0])?;
    if items.is_empty() {
        return Ok(String::new());
    }
    let first = resolve_bound_index(&args[1], items.len())?.max(0) as usize;
    let last_signed = resolve_bound_index(&args[2], items.len())?;
    if last_signed < 0 || first >= items.len() || (last_signed as usize) < first {
        return Ok(String::new());
    }
    let last = (last_signed as usize).min(items.len() - 1);
    Ok(format_tcl_list(&items[first..=last]))
}

fn cmd_lassign(interp: &mut TclInterp, args: &[String]) -> Result<String, ScriptError> {
    let Some(list_str) = args.first() else {
        return Err(ScriptError::Eval(
            "wrong # args: should be \"lassign list ?varName ...?\"".into(),
        ));
    };
    let items = parse_tcl_list(list_str)?;
    let vars = args.get(1..).unwrap_or(&[]);
    for (idx, var_spec) in vars.iter().enumerate() {
        let (name, arr_idx) = split_var_spec(var_spec);
        interp.try_set_var(name, arr_idx, items.get(idx).cloned().unwrap_or_default())?;
    }
    if vars.len() < items.len() {
        Ok(format_tcl_list(&items[vars.len()..]))
    } else {
        Ok(String::new())
    }
}

fn cmd_split(args: &[String]) -> Result<String, ScriptError> {
    if args.is_empty() || args.len() > 2 {
        return Err(ScriptError::Eval(
            "wrong # args: should be \"split string ?splitChars?\"".into(),
        ));
    }
    let s = &args[0];
    let split_chars = args.get(1).map_or(" \t\n\r", String::as_str);
    if s.is_empty() {
        return Ok(String::new());
    }
    let parts: Vec<String> = if split_chars.is_empty() {
        s.chars().map(|c| c.to_string()).collect()
    } else {
        s.split(|c| split_chars.contains(c))
            .map(ToOwned::to_owned)
            .collect()
    };
    Ok(format_tcl_list(&parts))
}

fn cmd_join(args: &[String], max_bytes: usize) -> Result<String, ScriptError> {
    if args.is_empty() || args.len() > 2 {
        return Err(ScriptError::Eval(
            "wrong # args: should be \"join list ?joinString?\"".into(),
        ));
    }
    let items = parse_tcl_list(&args[0])?;
    let sep = args.get(1).map_or(" ", String::as_str);
    let between = sep.len().saturating_mul(items.len().saturating_sub(1));
    let own: usize = items.iter().map(String::len).sum();
    check_size(own.saturating_add(between), max_bytes)?;
    Ok(items.join(sep))
}

/// Refuse a result that no variable could hold, before it is made.
fn check_size(bytes: usize, max_bytes: usize) -> Result<(), ScriptError> {
    if bytes > max_bytes {
        return Err(ScriptError::LimitExceeded(
            "tcl value exceeded max_var_bytes",
        ));
    }
    Ok(())
}

fn cmd_string(args: &[String], max_bytes: usize) -> Result<String, ScriptError> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err(ScriptError::Eval("wrong # args: string subcommand".into()));
    };
    match sub {
        "length" => Ok(args.get(1).map_or(0, |s| s.chars().count()).to_string()),
        "tolower" => Ok(args.get(1).map_or_else(String::new, |s| s.to_lowercase())),
        "toupper" => Ok(args.get(1).map_or_else(String::new, |s| s.to_uppercase())),
        "trim" => {
            let s = args.get(1).map_or("", String::as_str);
            let chars = args.get(2).map(String::as_str);
            Ok(match chars {
                Some(c) => s.trim_matches(|ch| c.contains(ch)).to_owned(),
                None => s.trim().to_owned(),
            })
        }
        "trimleft" => {
            let s = args.get(1).map_or("", String::as_str);
            let chars = args.get(2).map(String::as_str);
            Ok(match chars {
                Some(c) => s.trim_start_matches(|ch| c.contains(ch)).to_owned(),
                None => s.trim_start().to_owned(),
            })
        }
        "trimright" => {
            let s = args.get(1).map_or("", String::as_str);
            let chars = args.get(2).map(String::as_str);
            Ok(match chars {
                Some(c) => s.trim_end_matches(|ch| c.contains(ch)).to_owned(),
                None => s.trim_end().to_owned(),
            })
        }
        "index" => {
            if args.len() != 3 {
                return Err(ScriptError::Eval("wrong # args: string index".into()));
            }
            let chars: Vec<char> = args[1].chars().collect();
            let Some(pos) = resolve_list_index(&args[2], chars.len())? else {
                return Ok(String::new());
            };
            Ok(chars.get(pos).map_or_else(String::new, |c| c.to_string()))
        }
        "range" => {
            if args.len() != 4 {
                return Err(ScriptError::Eval("wrong # args: string range".into()));
            }
            let chars: Vec<char> = args[1].chars().collect();
            if chars.is_empty() {
                return Ok(String::new());
            }
            let first = resolve_bound_index(&args[2], chars.len())?.max(0) as usize;
            let last_s = resolve_bound_index(&args[3], chars.len())?;
            if last_s < 0 || first >= chars.len() || (last_s as usize) < first {
                return Ok(String::new());
            }
            let last = (last_s as usize).min(chars.len() - 1);
            Ok(chars[first..=last].iter().collect())
        }
        "first" | "last" => {
            if args.len() < 3 {
                return Err(ScriptError::Eval("wrong # args: string first/last".into()));
            }
            let needle = &args[1];
            let haystack = &args[2];
            let found = if sub == "first" {
                haystack.find(needle)
            } else {
                haystack.rfind(needle)
            };
            Ok(found
                .map(|b| haystack[..b].chars().count() as isize)
                .unwrap_or(-1)
                .to_string())
        }
        "equal" => {
            if args.len() < 3 {
                return Err(ScriptError::Eval("wrong # args: string equal".into()));
            }
            let nocase = args.iter().any(|a| a == "-nocase");
            let a = &args[args.len() - 2];
            let b = &args[args.len() - 1];
            let eq = if nocase {
                a.eq_ignore_ascii_case(b)
            } else {
                a == b
            };
            Ok(i64::from(eq).to_string())
        }
        "compare" => {
            if args.len() < 3 {
                return Err(ScriptError::Eval("wrong # args: string compare".into()));
            }
            let a = &args[args.len() - 2];
            let b = &args[args.len() - 1];
            Ok(match a.cmp(b) {
                std::cmp::Ordering::Less => "-1",
                std::cmp::Ordering::Equal => "0",
                std::cmp::Ordering::Greater => "1",
            }
            .to_owned())
        }
        "match" => {
            if args.len() < 3 {
                return Err(ScriptError::Eval("wrong # args: string match".into()));
            }
            let nocase = args.iter().any(|a| a == "-nocase");
            let pat = &args[args.len() - 2];
            let target = &args[args.len() - 1];
            let hit = if nocase {
                glob_match(&pat.to_ascii_lowercase(), &target.to_ascii_lowercase())
            } else {
                glob_match(pat, target)
            };
            Ok(i64::from(hit).to_string())
        }
        "map" => {
            if args.len() < 3 {
                return Err(ScriptError::Eval("wrong # args: string map".into()));
            }
            let pairs = parse_tcl_list(&args[args.len() - 2])?;
            let mut out = args[args.len() - 1].clone();
            for chunk in pairs.as_chunks::<2>().0 {
                if !chunk[0].is_empty() {
                    let found = out.matches(chunk[0].as_str()).count();
                    let added = found.saturating_mul(chunk[1].len());
                    let kept = out
                        .len()
                        .saturating_sub(found.saturating_mul(chunk[0].len()));
                    check_size(kept.saturating_add(added), max_bytes)?;
                    out = out.replace(&chunk[0], &chunk[1]);
                }
            }
            Ok(out)
        }
        _ => Err(ScriptError::Eval(format!(
            "unknown string subcommand `{sub}`"
        ))),
    }
}

fn cmd_format(args: &[String]) -> Result<String, ScriptError> {
    let Some(fmt) = args.first() else {
        return Err(ScriptError::Eval(
            "wrong # args: should be \"format formatString ?arg ...?\"".into(),
        ));
    };
    let mut out = String::new();
    let mut arg_idx = 1usize;
    let bytes = fmt.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        let rest = &fmt[i..];
        if !rest.starts_with('%') {
            let ch = rest.chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if rest.starts_with("%%") {
            out.push('%');
            i += 2;
            continue;
        }
        let mut j = 1usize;
        while matches!(bytes.get(i + j), Some(b'-' | b'+' | b' ' | b'#' | b'0')) {
            j += 1;
        }
        while matches!(bytes.get(i + j), Some(b'0'..=b'9')) {
            j += 1;
        }
        let mut prec: Option<usize> = None;
        if bytes.get(i + j) == Some(&b'.') {
            j += 1;
            let p_start = i + j;
            while matches!(bytes.get(i + j), Some(b'0'..=b'9')) {
                j += 1;
            }
            prec = fmt[p_start..i + j].parse::<usize>().ok();
        }
        let Some(&spec_b) = bytes.get(i + j) else {
            return Err(ScriptError::Eval("incomplete format specifier".into()));
        };
        j += 1;
        let arg = args.get(arg_idx).ok_or_else(|| {
            ScriptError::Eval("not enough arguments for all format specifiers".into())
        })?;
        arg_idx += 1;

        match spec_b {
            b's' => out.push_str(arg),
            b'd' | b'i' | b'u' => {
                let n = arg.trim().parse::<i64>().map_err(|_| {
                    ScriptError::Eval(format!("expected integer but got \"{arg}\""))
                })?;
                out.push_str(&n.to_string());
            }
            b'x' => {
                let n = arg.trim().parse::<i64>().map_err(|_| {
                    ScriptError::Eval(format!("expected integer but got \"{arg}\""))
                })?;
                out.push_str(&format!("{n:x}"));
            }
            b'X' => {
                let n = arg.trim().parse::<i64>().map_err(|_| {
                    ScriptError::Eval(format!("expected integer but got \"{arg}\""))
                })?;
                out.push_str(&format!("{n:X}"));
            }
            b'f' => {
                let f = arg
                    .trim()
                    .parse::<f64>()
                    .map_err(|_| ScriptError::Eval(format!("expected float but got \"{arg}\"")))?;
                let p = prec.unwrap_or(6).min(15);
                out.push_str(&format!("{f:.p$}"));
            }
            b'g' => {
                let f = arg
                    .trim()
                    .parse::<f64>()
                    .map_err(|_| ScriptError::Eval(format!("expected float but got \"{arg}\"")))?;
                out.push_str(&format_sig_figs(f, prec.unwrap_or(6)));
            }
            b'e' => {
                let f = arg
                    .trim()
                    .parse::<f64>()
                    .map_err(|_| ScriptError::Eval(format!("expected float but got \"{arg}\"")))?;
                let p = prec.unwrap_or(6).min(15);
                out.push_str(&format!("{f:.p$e}"));
            }
            other => {
                return Err(ScriptError::Eval(format!(
                    "unsupported format specifier %{}",
                    other as char
                )));
            }
        }
        i += j;
    }
    Ok(out)
}

fn cmd_scan(interp: &mut TclInterp, args: &[String]) -> Result<String, ScriptError> {
    let [input, fmt, var_names @ ..] = args else {
        return Err(ScriptError::Eval(
            "wrong # args: should be \"scan string format ?varName ...?\"".into(),
        ));
    };
    let mut in_pos = 0usize;
    let mut fmt_pos = 0usize;
    let mut matched = 0usize;
    let mut values: Vec<Option<String>> = Vec::new();
    let mut assign_targets: Vec<Option<&str>> = Vec::new();
    let mut var_idx = 0usize;

    while fmt_pos < fmt.len() {
        let f_rest = fmt.get(fmt_pos..).unwrap_or("");
        let Some(f_ch) = f_rest.chars().next() else {
            break;
        };
        if f_ch.is_ascii_whitespace() {
            while let Some(c) = fmt.get(fmt_pos..).and_then(|s| s.chars().next()) {
                if c.is_ascii_whitespace() {
                    fmt_pos += c.len_utf8();
                } else {
                    break;
                }
            }
            in_pos = skip_ws(input, in_pos);
            continue;
        }
        if f_ch != '%' {
            let Some(i_ch) = input.get(in_pos..).and_then(|s| s.chars().next()) else {
                break;
            };
            if i_ch != f_ch {
                break;
            }
            in_pos += i_ch.len_utf8();
            fmt_pos += f_ch.len_utf8();
            continue;
        }
        fmt_pos += 1;
        if fmt.get(fmt_pos..).is_some_and(|s| s.starts_with('%')) {
            let Some(i_ch) = input.get(in_pos..).and_then(|s| s.chars().next()) else {
                break;
            };
            if i_ch != '%' {
                break;
            }
            in_pos += 1;
            fmt_pos += 1;
            continue;
        }

        let mut suppress = false;
        if fmt.get(fmt_pos..).is_some_and(|s| s.starts_with('*')) {
            suppress = true;
            fmt_pos += 1;
        }
        let w_start = fmt_pos;
        while let Some(b) = fmt.as_bytes().get(fmt_pos) {
            if b.is_ascii_digit() {
                fmt_pos += 1;
            } else {
                break;
            }
        }
        let width = if fmt_pos > w_start {
            fmt.get(w_start..fmt_pos)
                .and_then(|s| s.parse::<usize>().ok())
        } else {
            None
        };
        if let Some(b'l' | b'h') = fmt.as_bytes().get(fmt_pos) {
            fmt_pos += 1;
        }
        let Some(spec) = fmt.get(fmt_pos..).and_then(|s| s.chars().next()) else {
            return Err(ScriptError::Eval("incomplete scan specifier".into()));
        };
        fmt_pos += spec.len_utf8();

        let captured = match spec {
            'n' => Some(in_pos.to_string()),
            'c' => {
                let count = width.unwrap_or(1).max(1);
                let mut end = in_pos;
                let mut taken = 0usize;
                for c in input.get(in_pos..).unwrap_or("").chars() {
                    if taken >= count {
                        break;
                    }
                    end += c.len_utf8();
                    taken += 1;
                }
                if taken == 0 {
                    None
                } else {
                    let s = input.get(in_pos..end).unwrap_or("").to_owned();
                    in_pos = end;
                    Some(s)
                }
            }
            's' => {
                in_pos = skip_ws(input, in_pos);
                let mut end = in_pos;
                for (taken, c) in input.get(in_pos..).unwrap_or("").chars().enumerate() {
                    if c.is_ascii_whitespace() || width.is_some_and(|w| taken >= w) {
                        break;
                    }
                    end += c.len_utf8();
                }
                if end == in_pos {
                    None
                } else {
                    let s = input.get(in_pos..end).unwrap_or("").to_owned();
                    in_pos = end;
                    Some(s)
                }
            }
            'd' | 'i' | 'u' | 'x' => {
                in_pos = skip_ws(input, in_pos);
                let slice = input.get(in_pos..).unwrap_or("");
                let (len, parsed) = scan_int_token(slice, spec, width);
                if len == 0 {
                    None
                } else {
                    in_pos += len;
                    parsed
                }
            }
            'e'..='g' => {
                in_pos = skip_ws(input, in_pos);
                let slice = input.get(in_pos..).unwrap_or("");
                let (len, parsed) = scan_float_token(slice, width);
                if len == 0 {
                    None
                } else {
                    in_pos += len;
                    parsed
                }
            }
            '[' => {
                let Some((negate, set_spec, new_fmt_pos)) = parse_scanset(fmt, fmt_pos) else {
                    return Err(ScriptError::Eval("unmatched '[' in scan format".into()));
                };
                fmt_pos = new_fmt_pos;
                let mut end = in_pos;
                for (taken, c) in input.get(in_pos..).unwrap_or("").chars().enumerate() {
                    if width.is_some_and(|w| taken >= w) {
                        break;
                    }
                    let in_set = scanset_contains(set_spec, c);
                    if in_set == negate {
                        break;
                    }
                    end += c.len_utf8();
                }
                if end == in_pos {
                    None
                } else {
                    let s = input.get(in_pos..end).unwrap_or("").to_owned();
                    in_pos = end;
                    Some(s)
                }
            }
            other => {
                return Err(ScriptError::Eval(format!(
                    "bad scan conversion character \"{other}\""
                )));
            }
        };

        let Some(val) = captured else {
            break;
        };
        if !suppress {
            if spec != 'n' {
                matched += 1;
            }
            if var_names.is_empty() {
                values.push(Some(val));
            } else {
                let target = var_names.get(var_idx).map(String::as_str);
                var_idx += 1;
                values.push(Some(val));
                assign_targets.push(target);
            }
        }
    }

    if var_names.is_empty() {
        let out_items: Vec<String> = values.into_iter().flatten().collect();
        return Ok(format_tcl_list(&out_items));
    }

    for (val_opt, target_opt) in values.into_iter().zip(assign_targets) {
        if let (Some(val), Some(var_spec)) = (val_opt, target_opt) {
            let (name, arr_idx) = split_var_spec(var_spec);
            interp.try_set_var(name, arr_idx, val)?;
        }
    }
    Ok(matched.to_string())
}

fn skip_ws(s: &str, mut pos: usize) -> usize {
    while let Some(c) = s.get(pos..).and_then(|r| r.chars().next()) {
        if c.is_ascii_whitespace() {
            pos += c.len_utf8();
        } else {
            break;
        }
    }
    pos
}

fn scan_int_token(s: &str, spec: char, width: Option<usize>) -> (usize, Option<String>) {
    let mut end = 0usize;
    let limit = width.unwrap_or(usize::MAX);
    let bytes = s.as_bytes();
    if end < bytes.len() && end < limit && matches!(bytes[end], b'+' | b'-') {
        end += 1;
    }
    let sign_end = end;
    let radix = match spec {
        'x' => {
            if end + 2 <= bytes.len()
                && end + 2 <= limit
                && bytes[end] == b'0'
                && matches!(bytes[end + 1], b'x' | b'X')
            {
                end += 2;
            }
            16
        }
        'i' => {
            if end + 2 <= bytes.len()
                && end + 2 <= limit
                && bytes[end] == b'0'
                && matches!(bytes[end + 1], b'x' | b'X')
            {
                end += 2;
                16
            } else if end < bytes.len() && end < limit && bytes[end] == b'0' {
                8
            } else {
                10
            }
        }
        _ => 10,
    };
    let digits_start = end;
    while end < bytes.len() && end < limit {
        let b = bytes[end];
        let ok = match radix {
            16 => b.is_ascii_hexdigit(),
            8 => matches!(b, b'0'..=b'7'),
            _ => b.is_ascii_digit(),
        };
        if ok {
            end += 1;
        } else {
            break;
        }
    }
    if end == digits_start && !(radix == 16 && digits_start > sign_end) {
        return (0, None);
    }
    let raw = s.get(..end).unwrap_or("");
    let negative = raw.starts_with('-');
    let unsigned = raw.trim_start_matches(['+', '-']);
    let body = if radix == 16 {
        unsigned
            .strip_prefix("0x")
            .or_else(|| unsigned.strip_prefix("0X"))
            .unwrap_or(unsigned)
    } else {
        unsigned
    };
    let Ok(mag) = i64::from_str_radix(body, radix) else {
        return (0, None);
    };
    let val = if negative { -mag } else { mag };
    (end, Some(val.to_string()))
}

fn scan_float_token(s: &str, width: Option<usize>) -> (usize, Option<String>) {
    let bytes = s.as_bytes();
    let limit = width.unwrap_or(usize::MAX);
    let mut end = 0usize;
    if end < bytes.len() && end < limit && matches!(bytes[end], b'+' | b'-') {
        end += 1;
    }
    let mut has_digits = false;
    while end < bytes.len() && end < limit && bytes[end].is_ascii_digit() {
        end += 1;
        has_digits = true;
    }
    if end < bytes.len() && end < limit && bytes[end] == b'.' {
        end += 1;
        while end < bytes.len() && end < limit && bytes[end].is_ascii_digit() {
            end += 1;
            has_digits = true;
        }
    }
    if !has_digits {
        return (0, None);
    }
    let saved_before_exp = end;
    if end < bytes.len() && end < limit && matches!(bytes[end], b'e' | b'E') {
        end += 1;
        if end < bytes.len() && end < limit && matches!(bytes[end], b'+' | b'-') {
            end += 1;
        }
        let exp_digits_start = end;
        while end < bytes.len() && end < limit && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if end == exp_digits_start {
            end = saved_before_exp;
        }
    }
    let raw = s.get(..end).unwrap_or("");
    let Ok(num) = raw.parse::<f64>() else {
        return (0, None);
    };
    if !num.is_finite() {
        return (0, None);
    }
    (end, Some(format_sig_figs(num, 12)))
}

fn parse_scanset(fmt: &str, mut pos: usize) -> Option<(bool, &str, usize)> {
    let mut negate = false;
    if fmt.get(pos..).is_some_and(|s| s.starts_with('^')) {
        negate = true;
        pos += 1;
    }
    let start = pos;
    if fmt.get(pos..).is_some_and(|s| s.starts_with(']')) {
        pos += 1;
    }
    let rel_end = fmt.get(pos..)?.find(']')?;
    let end = pos + rel_end;
    Some((negate, fmt.get(start..end)?, end + 1))
}

fn scanset_contains(spec: &str, target: char) -> bool {
    let chars: Vec<char> = spec.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if i + 2 < chars.len() && chars[i + 1] == '-' {
            let lo = chars[i];
            let hi = chars[i + 2];
            if lo <= target && target <= hi {
                return true;
            }
            i += 3;
        } else {
            if chars[i] == target {
                return true;
            }
            i += 1;
        }
    }
    false
}

fn cmd_regexp(interp: &mut TclInterp, args: &[String]) -> Result<String, ScriptError> {
    let mut nocase = false;
    let mut inline = false;
    let mut all = false;
    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-nocase" => nocase = true,
            "-inline" => inline = true,
            "-all" => all = true,
            "-expanded" => {}
            "--" => {
                i += 1;
                break;
            }
            s if s.starts_with('-') => {}
            _ => break,
        }
        i += 1;
    }
    if i + 2 > args.len() {
        return Err(ScriptError::Eval("wrong # args: regexp".into()));
    }
    let pat = &args[i];
    let text = &args[i + 1];
    let vars = &args[i + 2..];
    let re = regex_lite::RegexBuilder::new(pat)
        .case_insensitive(nocase)
        .size_limit(1 << 20)
        .build()
        .map_err(|e| ScriptError::Eval(format!("invalid regexp `{pat}`: {e}")))?;

    if inline {
        let mut results = Vec::new();
        if all {
            for caps in re.captures_iter(text) {
                for m in caps.iter() {
                    results.push(m.map_or_else(String::new, |v| v.as_str().to_owned()));
                }
            }
        } else if let Some(caps) = re.captures(text) {
            for m in caps.iter() {
                results.push(m.map_or_else(String::new, |v| v.as_str().to_owned()));
            }
        }
        return Ok(format_tcl_list(&results));
    }

    let Some(caps) = re.captures(text) else {
        return Ok("0".into());
    };
    for (idx, var_spec) in vars.iter().enumerate() {
        let val = caps
            .get(idx)
            .map_or_else(String::new, |m| m.as_str().to_owned());
        let (name, arr_idx) = split_var_spec(var_spec);
        interp.try_set_var(name, arr_idx, val)?;
    }
    Ok("1".into())
}

fn cmd_regsub(interp: &mut TclInterp, args: &[String]) -> Result<String, ScriptError> {
    let mut nocase = false;
    let mut all = false;
    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-nocase" => nocase = true,
            "-all" => all = true,
            "--" => {
                i += 1;
                break;
            }
            s if s.starts_with('-') => {}
            _ => break,
        }
        i += 1;
    }
    if i + 3 > args.len() {
        return Err(ScriptError::Eval("wrong # args: regsub".into()));
    }
    let pat = &args[i];
    let text = &args[i + 1];
    let sub_spec = &args[i + 2];
    let re = regex_lite::RegexBuilder::new(pat)
        .case_insensitive(nocase)
        .size_limit(1 << 20)
        .build()
        .map_err(|e| ScriptError::Eval(format!("invalid regsub `{pat}`: {e}")))?;

    let max_bytes = interp.limits.max_var_bytes;
    let references = sub_spec.matches('$').count();
    let mut replaced = String::new();
    let mut kept_to = 0;
    for caps in re
        .captures_iter(text)
        .take(if all { usize::MAX } else { 1 })
    {
        let Some(found) = caps.get(0) else {
            continue;
        };
        // No group is longer than the whole match.
        let most = references
            .saturating_mul(found.len())
            .saturating_add(sub_spec.len());
        let before = text.get(kept_to..found.start()).unwrap_or_default();
        let size = replaced.len().saturating_add(before.len());
        check_size(size.saturating_add(most), max_bytes)?;
        replaced.push_str(before);
        caps.expand(sub_spec, &mut replaced);
        kept_to = found.end();
    }
    replaced.push_str(text.get(kept_to..).unwrap_or_default());
    if let Some(var_spec) = args.get(i + 3) {
        let (name, arr_idx) = split_var_spec(var_spec);
        interp.try_set_var(name, arr_idx, replaced)?;
        Ok(i64::from(re.is_match(text)).to_string())
    } else {
        Ok(replaced)
    }
}

/// What cannot be calculated comes back the way xschem gives it, as a Tcl list. The braces matter:
/// `a={ 1.0u * 2.0u }` is a formula for ngspice, and without them it is three words.
fn formula_or_value(value: String, formula: &str, args: &[String]) -> String {
    if value == formula {
        format_tcl_list(args)
    } else {
        value
    }
}

/// Largest file that `read_data` puts into a netlist.
const MAX_DATA_FILE_BYTES: usize = 16 * 1024 * 1024;

/// xschem's `abs_sym_path file ?extension?`: the file in the library folders.
fn cmd_abs_sym_path(interp: &TclInterp, args: &[String], vfs: &dyn ScriptVfs) -> String {
    let mut file = args.first().cloned().unwrap_or_default();
    if let Some(ext) = args.get(1).filter(|e| !e.is_empty()) {
        let tail = file.rfind('/').map_or(0, |i| i + 1);
        if let Some(dot) = file.get(tail..).and_then(|t| t.rfind('.')) {
            file.truncate(tail + dot);
        }
        file.push_str(ext);
    }
    if file.is_empty() || is_absolute(&file) || file.contains("://") {
        return file;
    }
    let here = vfs.current_dir();
    let paths = interp.get_global("XSCHEM_LIBRARY_PATH").unwrap_or_default();
    let local = format!("{here}/{}", file.trim_start_matches("./"));
    std::iter::once(local.clone())
        .chain(
            library_folders(paths)
                .into_iter()
                .map(|dir| format!("{dir}/{file}")),
        )
        .find(|path| vfs.exists(path))
        .unwrap_or(local)
}

fn cmd_file(args: &[String], vfs: &dyn ScriptVfs) -> Result<String, ScriptError> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err(ScriptError::Eval("wrong # args: file option name".into()));
    };
    match sub {
        "join" => Ok(join_paths(&args[1..])),
        "dirname" => {
            let p = args.get(1).map_or("", String::as_str);
            Ok(path_dirname(p))
        }
        "tail" => {
            let p = args.get(1).map_or("", String::as_str);
            Ok(p.rsplit('/').next().unwrap_or(p).to_owned())
        }
        "rootname" => {
            let p = args.get(1).map_or("", String::as_str);
            let tail_start = p.rfind('/').map_or(0, |i| i + 1);
            if let Some(dot) = p[tail_start..].rfind('.') {
                Ok(p[..tail_start + dot].to_owned())
            } else {
                Ok(p.to_owned())
            }
        }
        "extension" => {
            let p = args.get(1).map_or("", String::as_str);
            let tail = p.rsplit('/').next().unwrap_or(p);
            Ok(tail
                .rfind('.')
                .map_or_else(String::new, |i| tail[i..].to_owned()))
        }
        "normalize" => {
            let p = args.get(1).map_or("", String::as_str);
            Ok(normalize_path(p, &vfs.current_dir()))
        }
        "exists" | "exist" => Ok(i64::from(args.get(1).is_some_and(|p| vfs.exists(p))).to_string()),
        "isdirectory" | "isdir" => {
            Ok(i64::from(args.get(1).is_some_and(|p| vfs.is_dir(p))).to_string())
        }
        // Start-up files often make their output folder. LunarSchem makes its own when it needs
        // one, and a script never writes to the disk.
        "mkdir" => Ok(String::new()),
        "isfile" => Ok(i64::from(args.get(1).is_some_and(|p| vfs.is_file(p))).to_string()),
        _ => Err(ScriptError::Eval(format!(
            "unsupported file subcommand `{sub}`"
        ))),
    }
}

fn cmd_info(
    interp: &TclInterp,
    args: &[String],
    vfs: &dyn ScriptVfs,
) -> Result<String, ScriptError> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err(ScriptError::Eval("wrong # args: info option".into()));
    };
    match sub {
        "exists" => {
            Ok(i64::from(args.get(1).is_some_and(|spec| interp.exists_var(spec, vfs))).to_string())
        }
        "script" => Ok(interp.current_script.clone()),
        "level" => Ok(interp.frame_depth().to_string()),
        "procs" => {
            let names: Vec<String> = interp.procs.keys().cloned().collect();
            Ok(format_tcl_list(&names))
        }
        "commands" => {
            let pat = args.get(1).map(String::as_str);
            let mut cmds = vec![
                "set", "if", "foreach", "for", "while", "switch", "proc", "expr", "ev", "ev7",
                "to_eng", "from_eng", "xschem", "lassign",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
            cmds.extend(interp.procs.keys().cloned());
            if let Some(p) = pat {
                cmds.retain(|c| glob_match(p, c));
            }
            Ok(format_tcl_list(&cmds))
        }
        _ => Ok(String::new()),
    }
}

fn cmd_source(
    interp: &mut TclInterp,
    args: &[String],
    vfs: &dyn ScriptVfs,
    host: &mut dyn ScriptHost,
) -> Result<String, ScriptError> {
    let Some(path) = args.first() else {
        return Err(ScriptError::Eval("wrong # args: source fileName".into()));
    };
    let text = vfs.read_to_string(path, interp.limits.max_script_bytes)?;
    let prev = std::mem::replace(&mut interp.current_script, path.clone());
    let res = interp.eval(&text, vfs, host);
    interp.current_script = prev;
    res
}

fn cmd_rename(interp: &mut TclInterp, args: &[String]) -> Result<String, ScriptError> {
    if args.len() != 2 {
        return Err(ScriptError::Eval(
            "wrong # args: should be \"rename oldName newName\"".into(),
        ));
    }
    let old = args[0].trim_start_matches("::");
    let new = args[1].trim_start_matches("::");
    if let Some(p) = interp.procs.remove(old)
        && !new.is_empty()
    {
        interp.procs.insert(new.to_owned(), p);
    }
    Ok(String::new())
}

fn cmd_xschem(
    interp: &mut TclInterp,
    args: &[String],
    host: &mut dyn ScriptHost,
) -> Result<String, ScriptError> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Ok(String::new());
    };
    match sub {
        "get" => {
            let key = args.get(1).map_or("", String::as_str);
            Ok(host
                .get_setting(key)
                .or_else(|| interp.get_global(key).map(str::to_owned))
                .unwrap_or_default())
        }
        "set" => {
            if let (Some(k), Some(v)) = (args.get(1), args.get(2)) {
                host.set_setting(k, v)?;
                interp.set_global(k, v.clone());
            }
            Ok(String::new())
        }
        "getprop" => {
            // xschem getprop instance <name> <prop> | xschem getprop symbol <name> <prop>
            let kind = args.get(1).map_or("", String::as_str);
            let target = args.get(2).map_or("", String::as_str);
            let prop = args.get(3).map_or("", String::as_str);
            Ok(match kind {
                "instance" => host.get_instance_prop(target, prop).unwrap_or_default(),
                "symbol" => host.get_symbol_prop(target, prop).unwrap_or_default(),
                _ => String::new(),
            })
        }
        "translate" => {
            let inst = args.get(1).map_or("", String::as_str);
            let attr = args.get(2).map_or("", String::as_str);
            Ok(host.translate_attr(inst, attr).unwrap_or_default())
        }
        "raw" => {
            if args.get(1).map(String::as_str) == Some("value") {
                let sig = args.get(2).map_or("", String::as_str);
                let idx = args
                    .get(3)
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(-1);
                Ok(host.raw_value(sig, idx).unwrap_or_default())
            } else {
                Ok(String::new())
            }
        }
        "selected_set" => Ok(format_tcl_list(&host.selected_instances())),
        _ => Ok(String::new()),
    }
}

fn resolve_list_index(spec: &str, len: usize) -> Result<Option<usize>, ScriptError> {
    let signed = resolve_bound_index(spec, len)?;
    if signed < 0 || (signed as usize) >= len {
        Ok(None)
    } else {
        Ok(Some(signed as usize))
    }
}

fn resolve_bound_index(spec: &str, len: usize) -> Result<isize, ScriptError> {
    if spec == "end" {
        return Ok(len as isize - 1);
    }
    if let Some(delta) = spec.strip_prefix("end-") {
        let d = delta
            .parse::<isize>()
            .map_err(|_| ScriptError::Eval(format!("bad index \"{spec}\"")))?;
        return Ok(len as isize - 1 - d);
    }
    spec.parse::<isize>()
        .map_err(|_| ScriptError::Eval(format!("bad index \"{spec}\"")))
}
