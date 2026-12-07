// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! `@prop` attribute template parser and text expander for symbol instances.

pub use ferroschem_core::parse_template_props;
use ferroschem_core::{EvalContext, InlineEvaluator, Instance, Properties, Symbol};

/// Inputs used by [`expand_template`] when rendering an instance's symbol text.
#[derive(Debug, Clone)]
pub struct TemplateContext<'a> {
    pub instance: &'a Instance,
    pub symbol: &'a Symbol,
    pub template_props: Properties,
    pub schematic_name: Option<&'a str>,
    pub hier_path: &'a str,
    pub show_sim_placeholders: bool,
}

impl<'a> TemplateContext<'a> {
    /// Construct a [`TemplateContext`], parsing `symbol.props.get("template")` once.
    #[must_use]
    pub fn new(
        instance: &'a Instance,
        symbol: &'a Symbol,
        schematic_name: Option<&'a str>,
        hier_path: &'a str,
    ) -> Self {
        let template_props = symbol
            .props
            .get("template")
            .map(parse_template_props)
            .unwrap_or_default();
        Self {
            instance,
            symbol,
            template_props,
            schematic_name,
            hier_path,
            show_sim_placeholders: false,
        }
    }
}

/// Expand `@token` / `%token` placeholders in symbol text for a placed [`Instance`].
///
/// Lookup precedence for `@<key>`:
/// 1. Predefined tokens (`@symname`, `@symname_ext`, `@symref`, `@schname`, `@schname_ext`,
///    `@#<idx>:<attr>`, `@path`, `@spice_get_*`).
/// 2. Placed `instance.props`.
/// 3. Default values parsed from `symbol.props["template"]`.
/// 4. Symbol-level `symbol.props`.
/// 5. Empty string `""` if unresolved.
#[must_use]
pub fn expand_template(input: &str, ctx: &TemplateContext<'_>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();

    while let Some((idx, ch)) = chars.next() {
        if ch == '\\' {
            if let Some((_, next_ch)) = chars.next() {
                out.push(next_ch);
            }
            continue;
        }

        if ch != '@' && ch != '%' {
            out.push(ch);
            continue;
        }

        let mut token_end = idx + ch.len_utf8();
        let mut paren_depth: usize = 0;
        let mut consumed_delimiter = false;

        while let Some(&(next_idx, next_ch)) = chars.peek() {
            if next_ch == '\\' {
                chars.next();
                consumed_delimiter = true;
                break;
            }
            if next_ch == '(' {
                paren_depth += 1;
                token_end = next_idx + 1;
                chars.next();
                continue;
            }
            if next_ch == ')' {
                if paren_depth == 0 {
                    break;
                }
                paren_depth -= 1;
                token_end = next_idx + 1;
                chars.next();
                continue;
            }
            if paren_depth == 0 {
                let is_second_at = token_end == idx + ch.len_utf8() && next_ch == '@';
                let is_token_char =
                    next_ch.is_ascii_alphanumeric() || matches!(next_ch, '_' | '#' | ':');
                if !is_second_at && !is_token_char {
                    break;
                }
            }
            token_end = next_idx + next_ch.len_utf8();
            chars.next();
        }

        let raw_token = &input[idx..token_end];
        if raw_token.len() == 1 && !consumed_delimiter {
            out.push(ch);
            continue;
        }
        let name = &raw_token[1..];
        resolve_token(name, raw_token, ctx, &mut out);
    }

    out
}

/// Expand `@token` placeholders first, then evaluate any inline script expressions
/// (such as `tcleval(...)`) via `evaluator`, falling back gracefully to `expanded`
/// on error so canvas rendering never blanks schematic or symbol text.
#[must_use]
pub fn expand_template_with_evaluator<'e>(
    input: &str,
    ctx: &TemplateContext<'_>,
    evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
) -> String {
    let expanded = expand_template(input, ctx);
    let Some(eval) = evaluator else {
        return expanded;
    };
    if !eval.needs_eval(&expanded) {
        return expanded;
    }
    let eval_ctx = EvalContext {
        instance: Some(ctx.instance),
        symbol: Some(ctx.symbol),
        schematic_name: ctx.schematic_name,
        hier_path: ctx.hier_path,
    };
    eval.eval_inline(&expanded, &eval_ctx).unwrap_or(expanded)
}

fn basename_with_ext(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn strip_cad_ext(name: &str) -> &str {
    for ext in [".sym", ".fsym", ".sch", ".fsch"] {
        if let Some(stem) = name.strip_suffix(ext) {
            return stem;
        }
    }
    name
}

fn is_sim_placeholder(name: &str) -> bool {
    name == "spice_get_node"
        || name.starts_with("spice_get_voltage")
        || name.starts_with("spice_get_current")
        || name.starts_with("spice_get_diff_voltage")
        || name.starts_with("spice_get_modelparam")
        || name.starts_with("spice_get_modelvoltage")
}

fn resolve_token(name: &str, raw_token: &str, ctx: &TemplateContext<'_>, out: &mut String) {
    match name {
        "symname" => {
            out.push_str(strip_cad_ext(basename_with_ext(&ctx.instance.symbol)));
            return;
        }
        "symname_ext" => {
            out.push_str(basename_with_ext(&ctx.instance.symbol));
            return;
        }
        "symref" => {
            out.push_str(&ctx.instance.symbol);
            return;
        }
        "schname" => {
            if let Some(sch) = ctx.schematic_name {
                out.push_str(strip_cad_ext(basename_with_ext(sch)));
            }
            return;
        }
        "schname_ext" => {
            if let Some(sch) = ctx.schematic_name {
                out.push_str(basename_with_ext(sch));
            }
            return;
        }
        "path" => {
            out.push_str(ctx.hier_path);
            return;
        }
        "time_last_modified" | "sym_last_modified" | "sch_last_modified" => {
            return;
        }
        _ => {}
    }

    if is_sim_placeholder(name) {
        if ctx.show_sim_placeholders {
            out.push_str(raw_token);
        }
        return;
    }

    if let Some(pin_expr) = name.strip_prefix('#') {
        resolve_pin_attr(pin_expr, ctx, out);
        return;
    }

    if let Some(val) = ctx.instance.props.get(name) {
        out.push_str(val);
    } else if let Some(val) = ctx.template_props.get(name) {
        out.push_str(val);
    } else if let Some(val) = ctx.symbol.props.get(name) {
        out.push_str(val);
    }
}

fn resolve_pin_attr(pin_expr: &str, ctx: &TemplateContext<'_>, out: &mut String) {
    let Some((idx_str, attr)) = pin_expr.split_once(':') else {
        return;
    };
    let Ok(idx) = idx_str.parse::<usize>() else {
        return;
    };
    let Some(pin) = ctx.symbol.pins.get(idx) else {
        return;
    };

    if attr == "name" {
        out.push_str(&pin.name);
        return;
    }
    if attr == "pinnumber" {
        let override_key = format!("pinnumber({})", pin.name);
        if let Some(val) = ctx.instance.props.get(&override_key) {
            out.push_str(val);
        } else if let Some(val) = pin.props.get("pinnumber") {
            out.push_str(val);
        }
        return;
    }
    if attr == "net_name" {
        // Net connectivity is computed in M3.
        return;
    }
    if let Some(val) = pin.props.get(attr) {
        out.push_str(val);
    }
}

#[cfg(test)]
mod tests {
    use ferroschem_core::{Pin, PinDirection, Point, Rotation};

    use super::*;

    fn sample_res_symbol() -> Symbol {
        let mut sym = Symbol::default();
        sym.props.set(
            "template",
            "name=R1\nvalue=1k\nfootprint=1206\ndevice=resistor\nm=1",
        );
        let mut p1 = Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0));
        p1.props.set("pinnumber", "1");
        let mut p2 = Pin::new("M", PinDirection::InOut, Point::new(0.0, 30.0));
        p2.props.set("pinnumber", "2");
        sym.pins.push(p1);
        sym.pins.push(p2);
        sym
    }

    #[test]
    fn parses_template_props_with_newlines_and_quotes() {
        let props =
            parse_template_props("name=l1 author=\"Stefan Schippers\"\nvalue=\"6.386\n+ TC1=0.1\"");
        assert_eq!(props.get("name"), Some("l1"));
        assert_eq!(props.get("author"), Some("Stefan Schippers"));
        assert_eq!(props.get("value"), Some("6.386\n+ TC1=0.1"));
    }

    #[test]
    fn expands_instance_overrides_template_defaults_pinnumbers_and_escapes() {
        let sym = sample_res_symbol();
        let mut inst_props = Properties::default();
        inst_props.set("name", "Rcx");
        inst_props.set("value", "6.386");
        inst_props.set("pinnumber(M)", "9");

        let inst = Instance {
            symbol: "devices/res.sym".to_owned(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            props: inst_props,
            raw_text: None,
            embedded_symbol: None,
        };

        let ctx = TemplateContext::new(&inst, &sym, Some("examples/Q1.sch"), "x1.");
        assert_eq!(expand_template("@name", &ctx), "Rcx");
        assert_eq!(expand_template("@value", &ctx), "6.386");
        assert_eq!(expand_template("m=@m", &ctx), "m=1");
        assert_eq!(expand_template("@symname", &ctx), "res");
        assert_eq!(expand_template("@symname_ext", &ctx), "res.sym");
        assert_eq!(expand_template("@schname", &ctx), "Q1");
        assert_eq!(expand_template("@schname_ext", &ctx), "Q1.sch");
        assert_eq!(expand_template("@path", &ctx), "x1.");
        assert_eq!(expand_template("@#0:pinnumber", &ctx), "1");
        assert_eq!(expand_template("@#1:pinnumber", &ctx), "9");
        assert_eq!(expand_template("@#0:name", &ctx), "P");
        assert_eq!(expand_template("@#0:net_name", &ctx), "");
        assert_eq!(expand_template("@spice_get_current", &ctx), "");
        assert_eq!(expand_template("(@name)", &ctx), "(Rcx)");
        assert_eq!(
            expand_template("\\@literal @name\\tail", &ctx),
            "@literal Rcxtail"
        );
    }
}
