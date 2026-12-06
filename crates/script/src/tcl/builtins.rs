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
            Ok(ev_with_vars(&expr_str, pr, &limits, &mut |k, idx| {
                interp.get_var(k, idx, vfs)
            }))
        }
        "ev7" => {
            let expr_str = args.join(" ");
            let limits = interp.limits;
            Ok(ev7_with_vars(&expr_str, &limits, &mut |k, idx| {
                interp.get_var(k, idx, vfs)
            }))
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
        "join" => cmd_join(args),
        "concat" => Ok(args
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")),
        "string" => cmd_string(args),
        "format" => cmd_format(args),
        "regexp" => cmd_regexp(interp, args),
        "regsub" => cmd_regsub(interp, args),
        "file" => cmd_file(args, vfs),
        "info" => cmd_info(interp, args, vfs),
        "pwd" => Ok(vfs.current_dir()),
        "source" => cmd_source(interp, args, vfs, host),
        "rename" => cmd_rename(interp, args),
        "xschem" => cmd_xschem(interp, args, host),
        "write_data" => Ok(String::new()),
        // Ignore Tk/GUI-only widget commands gracefully when `has_x` is unset.
        "menu" | "textwindow" | "tk_messageBox" => Ok(String::new()),
        other => Err(ScriptError::Eval(format!(
            "invalid command name \"{other}\""
        ))),
    }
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

fn cmd_join(args: &[String]) -> Result<String, ScriptError> {
    if args.is_empty() || args.len() > 2 {
        return Err(ScriptError::Eval(
            "wrong # args: should be \"join list ?joinString?\"".into(),
        ));
    }
    let items = parse_tcl_list(&args[0])?;
    let sep = args.get(1).map_or(" ", String::as_str);
    Ok(items.join(sep))
}

fn cmd_string(args: &[String]) -> Result<String, ScriptError> {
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
            for chunk in pairs.chunks_exact(2) {
                if !chunk[0].is_empty() {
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

    let replaced = if all {
        re.replace_all(text, sub_spec.as_str()).into_owned()
    } else {
        re.replace(text, sub_spec.as_str()).into_owned()
    };
    if let Some(var_spec) = args.get(i + 3) {
        let (name, arr_idx) = split_var_spec(var_spec);
        interp.try_set_var(name, arr_idx, replaced)?;
        Ok(i64::from(re.is_match(text)).to_string())
    } else {
        Ok(replaced)
    }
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

fn join_paths(parts: &[String]) -> String {
    let mut acc = String::new();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        if part.starts_with('/') || acc.is_empty() {
            acc = part.clone();
        } else {
            if !acc.ends_with('/') {
                acc.push('/');
            }
            acc.push_str(part);
        }
    }
    acc
}

fn path_dirname(p: &str) -> String {
    let trimmed = p.trim_end_matches('/');
    match trimmed.rsplit_once('/') {
        Some(("", _)) => "/".to_owned(),
        Some((dir, _)) => dir.to_owned(),
        None => ".".to_owned(),
    }
}

fn normalize_path(p: &str, cwd: &str) -> String {
    let abs = if p.starts_with('/') {
        p.to_owned()
    } else {
        join_paths(&[cwd.to_owned(), p.to_owned()])
    };
    let leading_slash = abs.starts_with('/');
    let mut stack: Vec<&str> = Vec::new();
    for seg in abs.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            other => stack.push(other),
        }
    }
    if leading_slash {
        format!("/{}", stack.join("/"))
    } else if stack.is_empty() {
        ".".to_owned()
    } else {
        stack.join("/")
    }
}
