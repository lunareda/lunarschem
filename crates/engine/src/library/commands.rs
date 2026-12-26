// SPDX-License-Identifier: GPL-3.0-or-later
//! Engine commands for querying component libraries (`lib.list`, `lib.search`,
//! `lib.inspect`) across Project, PDK/User, and Built-in Fundamental layers.

use std::collections::{BTreeMap, BTreeSet};

use lunarschem_core::{Document, EmptyResolver, Symbol, SymbolResolver, parse_template_props};
use lunarschem_render::{
    LayerPalette, PalettePreset, RenderOptions, Scene2d, SceneOptions, render_png,
};
use serde_json::{Value, json};

use super::catalog::{
    CatalogEntry, LibraryInfo, LibraryKind, score_catalog_entry, symbol_display_name,
};
use super::fundamentals::builtin_fundamentals;
use crate::{EngineError, Session, base64, parse_bool_param, parse_u32_param};

const DEFAULT_LIST_LIMIT: usize = 200;
const MAX_LIST_LIMIT: usize = 1000;
const DEFAULT_SEARCH_LIMIT: usize = 50;
const MAX_SEARCH_LIMIT: usize = 200;

impl Session {
    pub(crate) fn cmd_lib_list(&self, params: &Value) -> Result<Value, EngineError> {
        let library_filter = optional_str_param(params, "library")?;
        let category_filter = optional_str_param(params, "category")?;
        let kind_filter = optional_kind_param(params)?;
        let limit = parse_usize_param(params, "limit", DEFAULT_LIST_LIMIT, MAX_LIST_LIMIT)?;
        let offset = parse_usize_param(params, "offset", 0, 100_000)?;

        let (libraries, all_entries) = self.collect_catalog();
        let categories: Vec<String> = all_entries
            .iter()
            .map(|e| e.category.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();

        let mut filtered: Vec<&CatalogEntry> = all_entries
            .iter()
            .filter(|entry| {
                library_filter.is_none_or(|lib| entry.library.eq_ignore_ascii_case(lib))
                    && category_filter.is_none_or(|cat| entry.category.eq_ignore_ascii_case(cat))
                    && kind_filter.is_none_or(|kind| entry.library_kind == kind)
            })
            .collect();

        filtered.sort_by(|a, b| {
            a.library_kind
                .cmp(&b.library_kind)
                .then_with(|| a.category.cmp(&b.category))
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.cmp(&b.id))
        });

        let total = filtered.len();
        let items: Vec<&CatalogEntry> = filtered.into_iter().skip(offset).take(limit).collect();

        Ok(json!({
            "libraries": libraries,
            "categories": categories,
            "total": total,
            "offset": offset,
            "limit": limit,
            "items": items,
        }))
    }

    pub(crate) fn cmd_lib_search(&self, params: &Value) -> Result<Value, EngineError> {
        let query = params
            .get("query")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                EngineError::InvalidParams("missing non-empty string parameter `query`".into())
            })?;
        let library_filter = optional_str_param(params, "library")?;
        let category_filter = optional_str_param(params, "category")?;
        let kind_filter = optional_kind_param(params)?;
        let limit = parse_usize_param(params, "limit", DEFAULT_SEARCH_LIMIT, MAX_SEARCH_LIMIT)?;

        let (_, all_entries) = self.collect_catalog();
        let mut ranked: Vec<(u32, &CatalogEntry)> = all_entries
            .iter()
            .filter(|entry| {
                library_filter.is_none_or(|lib| entry.library.eq_ignore_ascii_case(lib))
                    && category_filter.is_none_or(|cat| entry.category.eq_ignore_ascii_case(cat))
                    && kind_filter.is_none_or(|kind| entry.library_kind == kind)
            })
            .filter_map(|entry| score_catalog_entry(entry, query).map(|s| (s, entry)))
            .collect();

        ranked.sort_by(|(sa, a), (sb, b)| {
            sb.cmp(sa)
                .then_with(|| a.library_kind.cmp(&b.library_kind))
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.cmp(&b.id))
        });

        let total = ranked.len();
        let items: Vec<Value> = ranked
            .into_iter()
            .take(limit)
            .map(|(score, entry)| {
                let mut val = serde_json::to_value(entry).unwrap_or(Value::Null);
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("score".to_owned(), Value::from(score));
                }
                val
            })
            .collect();

        Ok(json!({
            "query": query,
            "total": total,
            "items": items,
        }))
    }

    pub(crate) fn cmd_lib_inspect(&mut self, params: &Value) -> Result<Value, EngineError> {
        let id = params
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                EngineError::InvalidParams("missing non-empty string parameter `id`".into())
            })?;

        self.ensure_symbol_loaded(id);

        let resolver = self.resolver();
        let sym = resolver
            .resolve_symbol(id)
            .ok_or_else(|| EngineError::InvalidParams(format!("symbol `{id}` not found")))?
            .clone();

        let (libraries, all_entries) = self.collect_catalog();
        let _ = libraries;
        let meta = find_catalog_entry(&all_entries, id);

        let template_raw = sym.props.get("template").unwrap_or("");
        let template_defaults: BTreeMap<String, String> = parse_template_props(template_raw)
            .iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        let props: BTreeMap<String, String> = sym
            .props
            .iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        let pins: Vec<Value> = sym
            .pins
            .iter()
            .map(|pin| {
                let pin_props: BTreeMap<String, String> = pin
                    .props
                    .iter()
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect();
                json!({
                    "name": pin.name,
                    "dir": pin.dir.as_str(),
                    "pos": { "x": pin.pos.x, "y": pin.pos.y },
                    "size": { "x": pin.size.x, "y": pin.size.y },
                    "props": pin_props,
                })
            })
            .collect();

        let mut out = json!({
            "id": meta.map_or_else(|| id.to_owned(), |m| m.id.clone()),
            "name": meta.map_or_else(|| symbol_display_name(id), |m| m.name.clone()),
            "library": meta.map_or_else(|| "project".to_owned(), |m| m.library.clone()),
            "library_kind": meta.map_or(LibraryKind::Project, |m| m.library_kind),
            "category": meta.map_or_else(|| "general".to_owned(), |m| m.category.clone()),
            "device_type": sym.props.get("type"),
            "description": sym.props.get("description").unwrap_or(""),
            "format": sym.props.get("format"),
            "template": sym.props.get("template"),
            "template_defaults": template_defaults,
            "pin_count": sym.pins.len(),
            "pins": pins,
            "props": props,
        });

        let render_png_flag = parse_bool_param(params, "render_png", false)?;
        if render_png_flag {
            let width = parse_u32_param(params, "width", 256)?.clamp(32, 1024);
            let height = parse_u32_param(params, "height", 256)?.clamp(32, 1024);
            let palette_name = optional_str_param(params, "palette")?.unwrap_or("dark_ic");
            let preset = PalettePreset::from_name(palette_name).ok_or_else(|| {
                EngineError::InvalidParams(format!(
                    "unknown palette `{palette_name}` (expected dark_ic, light_cad, or paper)"
                ))
            })?;
            let png_b64 = render_symbol_preview_png(&sym, width, height, preset)?;
            if let Some(obj) = out.as_object_mut() {
                obj.insert("png_base64".to_owned(), Value::String(png_b64));
                obj.insert("width".to_owned(), Value::from(width));
                obj.insert("height".to_owned(), Value::from(height));
            }
        }

        Ok(out)
    }

    fn collect_catalog(&self) -> (Vec<LibraryInfo>, Vec<CatalogEntry>) {
        let builtins = builtin_fundamentals();
        let mut libraries = Vec::new();
        let mut entries = Vec::new();
        let mut seen_ids = BTreeSet::new();

        // 1. Project library (highest precedence).
        let proj_names = self.library.symbol_names();
        libraries.push(LibraryInfo {
            name: "project".to_owned(),
            kind: LibraryKind::Project,
            root_path: None,
            symbol_count: proj_names.len(),
            model_dirs: Vec::new(),
        });
        for key in proj_names {
            if let Some(sym) = self.library.resolve_symbol(key) {
                let norm_id = key.to_owned();
                seen_ids.insert(norm_id.clone());
                // Imported third-party models live under `downloaded/<library>/`.
                let downloaded = norm_id.strip_prefix("downloaded/");
                let (library, kind, category) = match downloaded {
                    Some(rest) => (
                        "downloaded",
                        LibraryKind::Downloaded,
                        rest.split_once('/')
                            .map_or("downloaded", |(lib, _)| lib)
                            .to_owned(),
                    ),
                    None => (
                        "project",
                        LibraryKind::Project,
                        norm_id
                            .split_once('/')
                            .map_or_else(|| "project".to_owned(), |(dir, _)| dir.to_owned()),
                    ),
                };
                entries.push(CatalogEntry {
                    id: norm_id.clone(),
                    name: symbol_display_name(&norm_id),
                    library: library.to_owned(),
                    library_kind: kind,
                    category,
                    device_type: sym.props.get("type").map(str::to_owned),
                    description: sym.props.get("description").unwrap_or("").to_owned(),
                    keywords: vec![library.to_owned()],
                    pin_count: Some(sym.pins.len()),
                });
            }
        }

        // 2. Attached external providers (PDK + User directories).
        if let Some(provider) = &self.library_provider {
            libraries.extend(provider.libraries().iter().cloned());
            for entry in provider.entries() {
                if seen_ids.insert(entry.id.clone()) {
                    entries.push(entry.clone());
                }
            }
        }

        // 3. Built-in Fundamental Component Library, then the starter models.
        libraries.push(builtins.info.clone());
        libraries.push(builtins.starter_info.clone());
        for entry in builtins.entries.iter().chain(&builtins.starter_entries) {
            if seen_ids.insert(entry.id.clone()) {
                entries.push(entry.clone());
            }
        }

        (libraries, entries)
    }
}

fn render_symbol_preview_png(
    sym: &Symbol,
    width: u32,
    height: u32,
    preset: PalettePreset,
) -> Result<String, EngineError> {
    let doc = Document::Symbol(sym.clone());
    let palette = LayerPalette::from_preset(preset);
    let scene = Scene2d::from_document_with_resolver(
        &doc,
        &palette,
        &SceneOptions::default(),
        &EmptyResolver,
        None,
        "",
    );
    let png = render_png(
        &scene,
        &RenderOptions {
            width,
            height,
            padding_px: 20.0,
            show_grid: false,
            ..RenderOptions::default()
        },
    )?;
    Ok(base64::encode(&png))
}

fn find_catalog_entry<'a>(entries: &'a [CatalogEntry], sym_ref: &str) -> Option<&'a CatalogEntry> {
    let norm = sym_ref.trim().replace('\\', "/");
    let clean = norm.strip_prefix("./").unwrap_or(&norm);
    if let Some(exact) = entries.iter().find(|e| e.id == clean) {
        return Some(exact);
    }
    let base = clean.rsplit('/').next().unwrap_or(clean);
    let stem = base
        .strip_suffix(".sym")
        .or_else(|| base.strip_suffix(".lsym"))
        .or_else(|| base.strip_suffix(".fsym"))
        .unwrap_or(base);
    entries.iter().find(|e| {
        let eb = e.id.rsplit('/').next().unwrap_or(&e.id);
        let estem = eb
            .strip_suffix(".sym")
            .or_else(|| eb.strip_suffix(".lsym"))
            .or_else(|| eb.strip_suffix(".fsym"))
            .unwrap_or(eb);
        eb == base || estem == stem
    })
}

fn optional_str_param<'a>(params: &'a Value, key: &str) -> Result<Option<&'a str>, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(|s| {
                let t = s.trim();
                if t.is_empty() { None } else { Some(t) }
            })
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a string"))),
    }
}

/// The `kind` filter of `lib.list` and `lib.search`.
fn optional_kind_param(params: &Value) -> Result<Option<LibraryKind>, EngineError> {
    optional_str_param(params, "kind")?
        .map(|raw| {
            LibraryKind::parse(raw).ok_or_else(|| {
                EngineError::InvalidParams(format!(
                    "unknown library kind `{raw}` (expected project, pdk, user, or builtin)"
                ))
            })
        })
        .transpose()
}

fn parse_usize_param(
    params: &Value,
    key: &str,
    default: usize,
    max: usize,
) -> Result<usize, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default.min(max)),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .map(|n| n.min(max))
            .ok_or_else(|| {
                EngineError::InvalidParams(format!("`{key}` must be a non-negative integer"))
            }),
    }
}

#[cfg(test)]
mod tests;
