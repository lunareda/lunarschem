// SPDX-License-Identifier: GPL-3.0-or-later
//! Allowlist-sanitized PDK `.spiceinit` / `spinit` parser and OSDI staging helpers.
//!
//! `ngspice` init files can contain interactive or shell commands if left unchecked.
//! [`sanitize_spiceinit`] validates every line against a strict declarative allowlist
//! (`set`/`setcs`, `unset`, `option`/`options`, `osdi`/`pre_osdi`, `codemodel`),
//! strips inline `;` comments, expands trusted PDK path variables (`$PDK_ROOT`, `$PDK`),
//! and produces both a native `.spiceinit` and a `wasm32`-safe subset (`wasm_text`)
//! that omits native `.osdi`/`.cm` loads with clear diagnostics.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::SimError;

/// Maximum `.spiceinit` / `spinit` source size accepted (64 KiB).
pub const MAX_SPICEINIT_BYTES: usize = 64 * 1024;
/// Maximum `.spiceinit` / `spinit` line count accepted.
pub const MAX_SPICEINIT_LINES: usize = 512;

const SAFE_SET_VARS: &[&str] = &[
    "ngbehavior",
    "ng_nomodcheck",
    "skywaterpdk",
    "sourcepath",
    "num_threads",
    "strict_errorhandling",
    "filetype",
    "units",
    "temp",
    "tnom",
    "scale",
    "csdf",
    "width",
    "nopage",
    "nomoremode",
    "noaskquit",
    "nosubckt",
    "controlswait",
    "klu",
    "ngdebug",
    "maxwarns",
    "warn",
    "xspice_enabled",
    "osdi_enabled",
];

const FORBIDDEN_INIT_TOKENS: &[&str] = &[
    "`", "$(", "&&", "||", "|", ">", "<", "shell", "system", "cshell", "pipe", "codeload",
];

/// Sanitized `.spiceinit` outputs for both native `ngspice` and `ngspice-wasm`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SanitizedSpiceInit {
    /// Complete sanitized `.spiceinit` text for native `ngspice` (includes `osdi` / `codemodel`).
    pub text: String,
    /// `wasm32`-safe subset omitting native `.osdi` / `.cm` binary loads.
    pub wasm_text: String,
    /// Resolved native `.osdi` library paths referenced by `osdi` / `pre_osdi` directives.
    pub osdi_libs: Vec<String>,
    /// Resolved native XSPICE `.cm` codemodel paths referenced by `codemodel` directives.
    pub codemodels: Vec<String>,
    /// Non-fatal warnings (for example when `.osdi` is stripped from `wasm_text`).
    pub diagnostics: Vec<String>,
}

/// Validate and normalize a raw `.spiceinit` / `spinit` script against a strict
/// declarative allowlist.
pub fn sanitize_spiceinit(
    raw: &str,
    osdi_base_dir: Option<&str>,
    pdk_vars: &BTreeMap<String, String>,
) -> Result<SanitizedSpiceInit, SimError> {
    if raw.len() > MAX_SPICEINIT_BYTES {
        return Err(SimError::LimitExceeded(
            "spiceinit exceeds MAX_SPICEINIT_BYTES",
        ));
    }
    if raw.contains('\0') {
        return Err(SimError::UnsafeDeck(
            "spiceinit contains NUL byte".to_owned(),
        ));
    }

    let mut native_out = String::new();
    let mut wasm_out = String::new();
    let mut osdi_libs = Vec::new();
    let mut codemodels = Vec::new();
    let mut diagnostics = Vec::new();

    for (idx, raw_line) in raw.lines().enumerate() {
        let line_no = idx + 1;
        if line_no > MAX_SPICEINIT_LINES {
            return Err(SimError::LimitExceeded(
                "spiceinit exceeds MAX_SPICEINIT_LINES",
            ));
        }
        let cleaned = strip_inline_semicolon_comment(raw_line);
        let trimmed = cleaned.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('*')
            || trimmed.starts_with('#')
            || trimmed.starts_with("//")
        {
            continue;
        }

        reject_dangerous_tokens(trimmed, line_no)?;

        let (kw, rest) = split_first_word(trimmed);
        let kw_lower = kw.to_ascii_lowercase();
        match kw_lower.as_str() {
            "set" | "setcs" => {
                let normalized = sanitize_set_directive(&kw_lower, rest, pdk_vars, line_no)?;
                let _ = writeln!(native_out, "{normalized}");
                let _ = writeln!(wasm_out, "{normalized}");
            }
            "unset" => {
                let var = rest.trim();
                let var_lower = var.to_ascii_lowercase();
                if !SAFE_SET_VARS.contains(&var_lower.as_str()) {
                    return Err(SimError::UnsafeDeck(format!(
                        "spiceinit line {line_no}: variable `{var}` is not in the safe unset allowlist"
                    )));
                }
                let _ = writeln!(native_out, "unset {var}");
                let _ = writeln!(wasm_out, "unset {var}");
            }
            "option" | "options" => {
                let opt_rest = rest.trim();
                if opt_rest.is_empty() {
                    return Err(SimError::InvalidConfig(format!(
                        "spiceinit line {line_no}: empty `option` directive"
                    )));
                }
                let expanded = expand_safe_vars(opt_rest, pdk_vars, line_no)?;
                reject_dangerous_tokens(&expanded, line_no)?;
                validate_option_tokens(&expanded, line_no)?;
                let _ = writeln!(native_out, "{kw_lower} {expanded}");
                let _ = writeln!(wasm_out, "{kw_lower} {expanded}");
            }
            "osdi" | "pre_osdi" => {
                let resolved =
                    sanitize_binary_lib_path(rest, "osdi", osdi_base_dir, pdk_vars, line_no)?;
                let _ = writeln!(native_out, "{kw_lower} {}", format_ngspice_arg(&resolved));
                osdi_libs.push(resolved.clone());
                diagnostics.push(format!(
                    "native OSDI library `{resolved}` requires Desktop or Local Bridge (omitted from ngspice-wasm)"
                ));
            }
            "codemodel" => {
                let resolved =
                    sanitize_binary_lib_path(rest, "cm", osdi_base_dir, pdk_vars, line_no)?;
                let _ = writeln!(native_out, "codemodel {}", format_ngspice_arg(&resolved));
                codemodels.push(resolved.clone());
                diagnostics.push(format!(
                    "native XSPICE codemodel `{resolved}` requires Desktop or Local Bridge (omitted from ngspice-wasm)"
                ));
            }
            "echo" => {
                // Benign informational echo; omit rather than emitting executable commands.
            }
            _ => {
                return Err(SimError::UnsafeDeck(format!(
                    "spiceinit line {line_no}: unsupported or unsafe directive `{kw}`"
                )));
            }
        }
    }

    Ok(SanitizedSpiceInit {
        text: native_out,
        wasm_text: wasm_out,
        osdi_libs,
        codemodels,
        diagnostics,
    })
}

/// Combine an optional raw PDK `.spiceinit`/`spinit`, extra `.osdi` libraries, and extra
/// `ngspice` init options into a validated [`SanitizedSpiceInit`] (returning `Ok(None)`
/// if no directives result).
pub fn build_spiceinit(
    raw_file: Option<&str>,
    osdi_base_dir: Option<&str>,
    extra_osdi_libs: &[String],
    extra_options: &[String],
    pdk_vars: &BTreeMap<String, String>,
) -> Result<Option<SanitizedSpiceInit>, SimError> {
    build_spiceinit_with_models(
        raw_file,
        osdi_base_dir,
        extra_osdi_libs,
        &[],
        extra_options,
        pdk_vars,
    )
}

/// Like [`build_spiceinit`], also staging extra compiled XSPICE `.cm` `codemodel` paths.
pub fn build_spiceinit_with_models(
    raw_file: Option<&str>,
    osdi_base_dir: Option<&str>,
    extra_osdi_libs: &[String],
    extra_codemodels: &[String],
    extra_options: &[String],
    pdk_vars: &BTreeMap<String, String>,
) -> Result<Option<SanitizedSpiceInit>, SimError> {
    let mut combined = String::new();
    if let Some(raw) = raw_file
        && !raw.trim().is_empty()
    {
        combined.push_str(raw);
        if !combined.ends_with('\n') {
            combined.push('\n');
        }
    }
    for opt in extra_options {
        let trimmed = opt.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("set ")
            || lower.starts_with("setcs ")
            || lower.starts_with("unset ")
            || lower.starts_with("option ")
            || lower.starts_with("options ")
            || lower.starts_with("osdi ")
            || lower.starts_with("pre_osdi ")
            || lower.starts_with("codemodel ")
        {
            let _ = writeln!(combined, "{trimmed}");
        } else {
            let _ = writeln!(combined, "option {trimmed}");
        }
    }
    for osdi in extra_osdi_libs {
        let trimmed = osdi.trim();
        if !trimmed.is_empty() {
            let _ = writeln!(combined, "pre_osdi {trimmed}");
        }
    }
    for cm in extra_codemodels {
        let trimmed = cm.trim();
        if !trimmed.is_empty() {
            let _ = writeln!(combined, "codemodel {trimmed}");
        }
    }

    if combined.trim().is_empty() {
        return Ok(None);
    }

    let sanitized = sanitize_spiceinit(&combined, osdi_base_dir, pdk_vars)?;
    if sanitized.text.trim().is_empty() && sanitized.wasm_text.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(sanitized))
}

/// Discover an explicit or PDK-directory `.spiceinit` / `spinit` file on native targets,
/// returning `Err` if an explicit path was supplied and does not exist.
#[cfg(not(target_arch = "wasm32"))]
pub fn discover_pdk_spiceinit_checked(
    model_dirs: &[String],
    explicit_path: Option<&str>,
) -> Result<Option<(std::path::PathBuf, std::path::PathBuf)>, SimError> {
    use std::path::{Path, PathBuf};

    if let Some(explicit) = explicit_path.map(str::trim).filter(|s| !s.is_empty()) {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            let base = path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."));
            return Ok(Some((path, base)));
        }
        return Err(SimError::InvalidConfig(format!(
            "explicit spiceinit file `{explicit}` was not found"
        )));
    }

    for dir_str in model_dirs {
        let dir = Path::new(dir_str);
        if !dir.is_dir() {
            continue;
        }
        for candidate in [".spiceinit", "spinit"] {
            let path = dir.join(candidate);
            // An empty file says nothing, and must not hide the one of another PDK.
            if path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
                return Ok(Some((path, dir.to_path_buf())));
            }
        }
    }
    Ok(None)
}

/// Discover an explicit or PDK-directory `.spiceinit` / `spinit` file on native targets.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn discover_pdk_spiceinit(
    model_dirs: &[String],
    explicit_path: Option<&str>,
) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    discover_pdk_spiceinit_checked(model_dirs, explicit_path)
        .ok()
        .flatten()
}

fn strip_inline_semicolon_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            ';' if !in_single && !in_double => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn reject_dangerous_tokens(line: &str, line_no: usize) -> Result<(), SimError> {
    if line.starts_with('!') {
        return Err(SimError::UnsafeDeck(format!(
            "spiceinit line {line_no}: shell escape `!` is not allowed"
        )));
    }
    let lower = line.to_ascii_lowercase();
    for tok in FORBIDDEN_INIT_TOKENS {
        if tok.chars().all(|c| c.is_ascii_alphabetic()) {
            // Check word boundary for keywords like `shell`, `system`, `pipe` so
            // filenames like `/path/pipe_cap.lib` are not falsely flagged.
            if contains_word(&lower, tok) {
                return Err(SimError::UnsafeDeck(format!(
                    "spiceinit line {line_no}: forbidden command `{tok}`"
                )));
            }
        } else if lower.contains(tok) {
            return Err(SimError::UnsafeDeck(format!(
                "spiceinit line {line_no}: forbidden shell token `{tok}`"
            )));
        }
    }
    if line.contains(';') {
        return Err(SimError::UnsafeDeck(format!(
            "spiceinit line {line_no}: `;` is not allowed inside quoted arguments"
        )));
    }
    Ok(())
}

fn contains_word(haystack: &str, word: &str) -> bool {
    let mut start = 0usize;
    while let Some(pos) = haystack[start..].find(word) {
        let abs = start + pos;
        let before_ok = abs == 0
            || !haystack[..abs]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        let after = abs + word.len();
        let after_ok = after >= haystack.len()
            || !haystack[after..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        if before_ok && after_ok {
            return true;
        }
        start = after;
    }
    false
}

fn split_first_word(s: &str) -> (&str, &str) {
    let trimmed = s.trim_start();
    match trimmed.find(char::is_whitespace) {
        Some(idx) => (&trimmed[..idx], trimmed[idx..].trim_start()),
        None => (trimmed, ""),
    }
}

fn sanitize_set_directive(
    kw: &str,
    rest: &str,
    pdk_vars: &BTreeMap<String, String>,
    line_no: usize,
) -> Result<String, SimError> {
    let trimmed = rest.trim();
    if trimmed.is_empty() {
        return Err(SimError::InvalidConfig(format!(
            "spiceinit line {line_no}: empty `{kw}` directive"
        )));
    }

    let first_var = trimmed.split(['=', ' ', '\t']).next().unwrap_or("").trim();
    if first_var.eq_ignore_ascii_case("sourcepath") {
        let expanded = expand_safe_vars(trimmed, pdk_vars, line_no)?;
        reject_dangerous_tokens(&expanded, line_no)?;
        validate_sourcepath_rhs(&expanded, line_no)?;
        return Ok(format!("{kw} {expanded}"));
    }

    let tokens = split_set_tokens(trimmed, line_no)?;
    let mut i = 0usize;
    while let Some(tok) = tokens.get(i) {
        if let Some((lhs, rhs)) = tok.split_once('=') {
            let var_lower = lhs.to_ascii_lowercase();
            if !SAFE_SET_VARS.contains(&var_lower.as_str()) {
                return Err(SimError::UnsafeDeck(format!(
                    "spiceinit line {line_no}: variable `{lhs}` is not in the safe set allowlist"
                )));
            }
            if rhs.is_empty() {
                // `var= value`
                i += 1;
                if tokens.get(i).is_none() {
                    return Err(SimError::InvalidConfig(format!(
                        "spiceinit line {line_no}: missing value after `{lhs}=`"
                    )));
                }
            }
            i += 1;
            continue;
        }

        let var_lower = tok.to_ascii_lowercase();
        if !SAFE_SET_VARS.contains(&var_lower.as_str()) {
            return Err(SimError::UnsafeDeck(format!(
                "spiceinit line {line_no}: variable `{tok}` is not in the safe set allowlist"
            )));
        }
        i += 1;
        if let Some(next_tok) = tokens.get(i) {
            if next_tok == "=" {
                i += 1;
                if tokens.get(i).is_none() {
                    return Err(SimError::InvalidConfig(format!(
                        "spiceinit line {line_no}: missing value after `{tok} =`"
                    )));
                }
                i += 1;
            } else if next_tok.starts_with('=') {
                i += 1;
            }
        }
    }

    let expanded = expand_safe_vars(trimmed, pdk_vars, line_no)?;
    reject_dangerous_tokens(&expanded, line_no)?;
    Ok(format!("{kw} {expanded}"))
}

fn validate_sourcepath_rhs(expanded: &str, line_no: usize) -> Result<(), SimError> {
    let after_name = expanded
        .get("sourcepath".len()..)
        .unwrap_or("")
        .trim_start();
    let Some(rhs) = after_name.strip_prefix('=') else {
        return Err(SimError::InvalidConfig(format!(
            "spiceinit line {line_no}: expected `sourcepath = ...`"
        )));
    };
    let rhs = rhs.trim();
    if let Some(inner) = rhs.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        for item in inner.split_ascii_whitespace() {
            if item.contains(['(', ')', ';', '`', '|', '>', '<', '"', '\'']) {
                return Err(SimError::UnsafeDeck(format!(
                    "spiceinit line {line_no}: unsafe token `{item}` in sourcepath"
                )));
            }
        }
        return Ok(());
    }
    if rhs.is_empty() || rhs.contains(['(', ')', ';', '`', '|', '>', '<']) {
        return Err(SimError::UnsafeDeck(format!(
            "spiceinit line {line_no}: invalid sourcepath assignment"
        )));
    }
    Ok(())
}

fn split_set_tokens(input: &str, line_no: usize) -> Result<Vec<String>, SimError> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;

    for ch in input.chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch.is_ascii_whitespace() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        } else if matches!(ch, '(' | ')' | '{' | '}') {
            return Err(SimError::UnsafeDeck(format!(
                "spiceinit line {line_no}: unsupported delimiter `{ch}` in `set` directive"
            )));
        } else {
            cur.push(ch);
        }
    }
    if quote.is_some() {
        return Err(SimError::InvalidConfig(format!(
            "spiceinit line {line_no}: unclosed quote in `set` directive"
        )));
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    if tokens.is_empty() {
        return Err(SimError::InvalidConfig(format!(
            "spiceinit line {line_no}: empty `set` directive"
        )));
    }
    Ok(tokens)
}

fn validate_option_tokens(expanded: &str, line_no: usize) -> Result<(), SimError> {
    for tok in expanded.split_ascii_whitespace() {
        let valid = tok
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '=' | '.' | '+' | '-' | ','));
        if !valid {
            return Err(SimError::UnsafeDeck(format!(
                "spiceinit line {line_no}: unsafe option token `{tok}`"
            )));
        }
    }
    Ok(())
}

fn sanitize_binary_lib_path(
    rest: &str,
    expected_ext: &str,
    osdi_base_dir: Option<&str>,
    pdk_vars: &BTreeMap<String, String>,
    line_no: usize,
) -> Result<String, SimError> {
    let trimmed = rest.trim();
    let (unquoted, was_quoted) = strip_matching_quotes_info(trimmed);
    if unquoted.is_empty() {
        return Err(SimError::InvalidConfig(format!(
            "spiceinit line {line_no}: missing .{expected_ext} library path"
        )));
    }
    if unquoted.contains(['"', '\'']) || unquoted.chars().any(char::is_control) {
        return Err(SimError::UnsafeDeck(format!(
            "spiceinit line {line_no}: embedded quotes or control chars rejected in .{expected_ext} path"
        )));
    }
    if !was_quoted && unquoted.chars().any(char::is_whitespace) {
        return Err(SimError::UnsafeDeck(format!(
            "spiceinit line {line_no}: multiple arguments rejected in .{expected_ext} directive"
        )));
    }
    let expanded = expand_safe_vars(unquoted, pdk_vars, line_no)?;
    reject_dangerous_tokens(&expanded, line_no)?;
    if expanded.contains('$') || expanded.contains(['"', '\'']) {
        return Err(SimError::InvalidConfig(format!(
            "spiceinit line {line_no}: unresolved or unsafe token in .{expected_ext} path `{expanded}`"
        )));
    }
    if expanded.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(SimError::UnsafeDeck(format!(
            "spiceinit line {line_no}: parent traversal `..` rejected in .{expected_ext} path"
        )));
    }

    let has_ext = expanded
        .rsplit('.')
        .next()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(expected_ext));
    if !has_ext {
        return Err(SimError::UnsafeDeck(format!(
            "spiceinit line {line_no}: expected .{expected_ext} file extension, got `{expanded}`"
        )));
    }

    let resolved = if is_absolute_path(&expanded) {
        expanded
    } else if let Some(base) = osdi_base_dir.filter(|b| !b.is_empty()) {
        let base_clean = base.trim_end_matches(['/', '\\']);
        let rel_clean = expanded.trim_start_matches("./");
        format!("{base_clean}/{rel_clean}")
    } else {
        expanded
    };

    Ok(resolved)
}

fn strip_matching_quotes_info(s: &str) -> (&str, bool) {
    if s.len() >= 2
        && ((s.starts_with('\'') && s.ends_with('\'')) || (s.starts_with('"') && s.ends_with('"')))
    {
        (&s[1..s.len() - 1], true)
    } else {
        (s, false)
    }
}

fn is_absolute_path(path: &str) -> bool {
    path.starts_with('/')
        || path.starts_with('\\')
        || (path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && path.as_bytes().get(1) == Some(&b':'))
}

fn format_ngspice_arg(arg: &str) -> String {
    if arg.chars().any(char::is_whitespace) {
        format!("\"{arg}\"")
    } else {
        arg.to_owned()
    }
}

fn expand_safe_vars(
    input: &str,
    pdk_vars: &BTreeMap<String, String>,
    line_no: usize,
) -> Result<String, SimError> {
    if !input.contains('$') {
        return Ok(input.to_owned());
    }

    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(dollar_idx) = rest.find('$') {
        out.push_str(&rest[..dollar_idx]);
        let after = &rest[dollar_idx + 1..];
        let (var_name, consumed) = if let Some(braced) = after.strip_prefix('{') {
            if let Some(close) = braced.find('}') {
                (&braced[..close], 1 + close + 1)
            } else {
                out.push('$');
                rest = after;
                continue;
            }
        } else {
            let len = after
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
            (&after[..len], len)
        };

        if var_name.is_empty() {
            out.push('$');
            rest = after;
            continue;
        }

        if var_name == "sourcepath" {
            // Preserve ngspice's built-in `$sourcepath` append token intact.
            out.push('$');
            out.push_str(var_name);
        } else if let Some(val) = pdk_vars.get(var_name) {
            if val.contains(['\n', '\r', '\0', ';', '`', '|', '>', '<', '"', '\''])
                || val.contains("$(")
            {
                return Err(SimError::UnsafeDeck(format!(
                    "spiceinit line {line_no}: unsafe characters in variable `{var_name}`"
                )));
            }
            out.push_str(val);
        } else {
            out.push('$');
            out.push_str(var_name);
        }
        rest = &after[consumed..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_real_sky130_and_ihp_spiceinit_directives() -> Result<(), SimError> {
        let sky130_spinit = "\
* .spiceinit for use with Skywater PDK and ngspice KLU
set ngbehavior=hsa     ; set compatibility for reading PDK libs
set skywaterpdk        ; skip some checks for faster lib loading
set ng_nomodcheck      ; don't check the model parameters
set num_threads=8      ; CPU processor cores available
option noinit          ; don't print operating point data
option klu             ; select KLU as matrix solver
";
        let sky = sanitize_spiceinit(sky130_spinit, None, &BTreeMap::new())?;
        assert!(sky.text.contains("set ngbehavior=hsa\n"));
        assert!(sky.text.contains("set skywaterpdk\n"));
        assert!(sky.text.contains("option klu\n"));
        assert_eq!(sky.text, sky.wasm_text);
        assert!(sky.osdi_libs.is_empty());

        let mut vars = BTreeMap::new();
        vars.insert("PDK_ROOT".to_owned(), "/pdks".to_owned());
        vars.insert("PDK".to_owned(), "ihp-sg13g2".to_owned());
        let ihp_init = "\
setcs sourcepath = ( $sourcepath $PDK_ROOT/$PDK/libs.tech/ngspice/models )
osdi '$PDK_ROOT/$PDK/libs.tech/ngspice/osdi/psp103.osdi'
osdi 'rel/r3_cmc.osdi'
";
        let ihp = sanitize_spiceinit(ihp_init, Some("/pdks/ihp-sg13g2/libs.tech/ngspice"), &vars)?;
        assert!(ihp.text.contains(
            "setcs sourcepath = ( $sourcepath /pdks/ihp-sg13g2/libs.tech/ngspice/models )"
        ));
        assert!(
            ihp.text
                .contains("osdi /pdks/ihp-sg13g2/libs.tech/ngspice/osdi/psp103.osdi")
        );
        assert!(
            ihp.text
                .contains("osdi /pdks/ihp-sg13g2/libs.tech/ngspice/rel/r3_cmc.osdi")
        );
        assert!(!ihp.wasm_text.contains("osdi"));
        assert_eq!(ihp.osdi_libs.len(), 2);
        assert_eq!(ihp.diagnostics.len(), 2);
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn an_empty_start_up_file_does_not_hide_the_next_one() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("ferroschem-init-{}", std::process::id()));
        let dirs = ["a", "b"].map(|d| root.join(d));
        for (dir, text) in dirs.iter().zip(["", "set ngbehavior=hsa\n"]) {
            std::fs::create_dir_all(dir)?;
            std::fs::write(dir.join(".spiceinit"), text)?;
        }
        let names = dirs.each_ref().map(|d| d.display().to_string());
        let found = discover_pdk_spiceinit_checked(&names, None);
        std::fs::remove_dir_all(&root)?;
        assert!(matches!(found, Ok(Some((_, dir))) if dir.ends_with("b")));
        Ok(())
    }

    #[test]
    fn rejects_shell_escapes_unknown_commands_and_non_osdi_loads() {
        let vars = BTreeMap::new();
        assert!(matches!(
            sanitize_spiceinit("shell rm -rf /\n", None, &vars),
            Err(SimError::UnsafeDeck(_))
        ));
        assert!(matches!(
            sanitize_spiceinit("!whoami\n", None, &vars),
            Err(SimError::UnsafeDeck(_))
        ));
        assert!(matches!(
            sanitize_spiceinit("set evil_var=1\n", None, &vars),
            Err(SimError::UnsafeDeck(_))
        ));
        assert!(matches!(
            sanitize_spiceinit("osdi /tmp/not_a_lib.so\n", None, &vars),
            Err(SimError::UnsafeDeck(_))
        ));
        assert!(matches!(
            sanitize_spiceinit("set ngbehavior=`id`\n", None, &vars),
            Err(SimError::UnsafeDeck(_))
        ));
        assert!(matches!(
            sanitize_spiceinit("osdi \"evil.so\" \"fake.osdi\"\n", None, &vars),
            Err(SimError::UnsafeDeck(_))
        ));
        assert!(matches!(
            sanitize_spiceinit("osdi ../evil.osdi\n", Some("/pdks/safe"), &vars),
            Err(SimError::UnsafeDeck(_))
        ));
        assert!(matches!(
            sanitize_spiceinit("set ngbehavior=hsa evil=1\n", None, &vars),
            Err(SimError::UnsafeDeck(_))
        ));
        assert!(matches!(
            sanitize_spiceinit("set ngbehavior=hsa > /tmp/pwn\n", None, &vars),
            Err(SimError::UnsafeDeck(_))
        ));

        let pre = sanitize_spiceinit("pre_osdi /pdks/a.osdi\n", None, &vars);
        assert!(
            pre.as_ref()
                .is_ok_and(|s| s.text.contains("pre_osdi /pdks/a.osdi"))
        );

        #[cfg(not(target_arch = "wasm32"))]
        {
            assert!(matches!(
                discover_pdk_spiceinit_checked(&[], Some("/definitely/missing/spiceinit_xyz")),
                Err(SimError::InvalidConfig(_))
            ));
        }
    }
}
