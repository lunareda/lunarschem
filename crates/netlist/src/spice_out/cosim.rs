// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
//! Verilog and VHDL blocks in a SPICE netlist.
//!
//! A schematic block made from a module header (symbol `type=hdl`, no `format`) becomes one
//! XSPICE `d_cosim` instance: its inputs, outputs and inouts are three bracketed lists, buses most
//! significant bit first, and `null` stands for an empty list. The model's library is not known
//! when netlisting, so the model carries the placeholder [`COSIM_PLACEHOLDER`] that the host
//! replaces once it has built the block (see [`replace_cosim_placeholders`]).
//!
//! Where a block pin meets an analog net, a converter is written into the netlist: an
//! `adc_bridge` for an input, a `dac_bridge` for an output and a `bidi_bridge` for an inout,
//! with the levels of the pin's logic family. A net that only joins blocks, or blocks and other
//! XSPICE devices (instances whose name starts with `A`, such as hand-placed bridges), stays
//! digital and gets no converter. Nothing is added to the schematic itself; every inserted
//! converter is listed in the [`CosimReport`].

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use ferroschem_core::{Instance, PinDirection, Schematic, Symbol, SymbolResolver};

use crate::NetlistError;
use crate::bus::expand_label;
use crate::connectivity::{ConnectivityGraph, InstanceIgnoreMode, SymbolRole};
use crate::cosim_ports::{COSIM_PORTS_COMMENT, port_list_text};
use crate::cosim_rules::{self, ConnectRule};
use crate::spice_format::is_pin_spice_ignored;
use crate::verilog_format::is_pin_verilog_ignored;

/// The text a `d_cosim` model carries in place of its library until the host builds it.
pub const COSIM_PLACEHOLDER: &str = "ferro-cosim:";

/// The family used when a block names none, or names one the project does not define.
pub const DEFAULT_LOGIC_FAMILY: &str = "default";

/// Most HDL block bits handled in one sheet.
const MAX_COSIM_BITS: usize = 4096;

/// Logic levels of one family, written into the converters' models as SPICE values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogicFamily {
    pub out_low: String,
    pub out_high: String,
    pub in_low: String,
    pub in_high: String,
    pub rise: String,
    pub fall: String,
}

impl Default for LogicFamily {
    fn default() -> Self {
        Self {
            out_low: "0".to_owned(),
            out_high: "1.8".to_owned(),
            in_low: "0.9".to_owned(),
            in_high: "0.9".to_owned(),
            rise: "100p".to_owned(),
            fall: "100p".to_owned(),
        }
    }
}

/// One HDL block written as a `d_cosim` instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosimBlockUse {
    pub sheet: String,
    pub instance: String,
    pub module: String,
    /// `verilog`, `systemverilog` or `vhdl`, from the symbol's `hdl_language`.
    #[serde(default)]
    pub language: String,
    /// Project-relative source files, from the symbol's `hdl_sources`.
    #[serde(default)]
    pub sources: Vec<String>,
}

/// One converter the netlister added between an analog net and a block pin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InsertedBridge {
    pub sheet: String,
    pub net: String,
    pub instance: String,
    pub pin: String,
    /// `in`, `out` or `inout`, seen from the block.
    pub direction: String,
    pub family: String,
    /// `adc_bridge`, `dac_bridge` or `bidi_bridge`.
    pub element: String,
    /// The connect rule that chose the family; empty when the block's own family applied.
    #[serde(default)]
    pub rule: String,
}

/// A digital node of the top sheet, with the schematic net it stands for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigitalNode {
    pub node: String,
    pub net: String,
}

/// What the netlister did for the HDL blocks of a design.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CosimReport {
    pub blocks: Vec<CosimBlockUse>,
    /// Each module once, in the order first used.
    pub modules: Vec<String>,
    pub bridges: Vec<InsertedBridge>,
    pub digital_nodes: Vec<DigitalNode>,
    pub warnings: Vec<String>,
}

impl CosimReport {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }
}

/// `true` when `inst` is a Verilog or VHDL block that the SPICE netlister writes itself.
#[must_use]
pub fn is_cosim_block(inst: &Instance, sym: &Symbol) -> bool {
    sym.props.get("type").map(str::trim) == Some("hdl")
        && inst.props.get("format").is_none()
        && sym.props.get("format").is_none()
}

/// Replace each `d_cosim` placeholder in `deck` with the model parameters `params_for` gives for
/// its module (for example `simulation="/cache/counter.so"`). A module it has no answer for is
/// returned as the error.
///
/// # Errors
/// The first module that `params_for` cannot supply.
pub fn replace_cosim_placeholders(
    deck: &str,
    mut params_for: impl FnMut(&str) -> Option<String>,
) -> Result<String, String> {
    let mut out = String::with_capacity(deck.len());
    let mut rest = deck;
    let marker = format!("simulation=\"{COSIM_PLACEHOLDER}");
    while let Some(at) = rest.find(&marker) {
        out.push_str(rest.get(..at).unwrap_or(""));
        let after = rest.get(at + marker.len()..).unwrap_or("");
        let Some(end) = after.find('"') else {
            return Err(after.chars().take(40).collect());
        };
        let module = after.get(..end).unwrap_or("");
        let Some(params) = params_for(module) else {
            return Err(module.to_owned());
        };
        out.push_str(&params);
        rest = after.get(end + 1..).unwrap_or("");
    }
    out.push_str(rest);
    Ok(out)
}

/// The modules whose placeholders appear in `deck`, each once.
#[must_use]
pub fn cosim_placeholder_modules(deck: &str) -> Vec<String> {
    let marker = format!("simulation=\"{COSIM_PLACEHOLDER}");
    let mut found = Vec::new();
    let mut rest = deck;
    while let Some(at) = rest.find(&marker) {
        let after = rest.get(at + marker.len()..).unwrap_or("");
        let end = after.find('"').unwrap_or(after.len());
        let module = after.get(..end).unwrap_or("").to_owned();
        if !module.is_empty() && !found.contains(&module) {
            found.push(module);
        }
        rest = after.get(end..).unwrap_or("");
    }
    found
}

/// What one sheet adds to the netlist.
pub(crate) struct SheetCosim {
    /// Instances written here, skipped by the ordinary instance writer.
    pub(crate) handled: BTreeSet<usize>,
    pub(crate) lines: Vec<String>,
}

/// One block pin, bit by bit.
struct PinUse {
    block: usize,
    pin: String,
    dir: Dir,
    bits: Vec<Option<String>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dir {
    In,
    Out,
    InOut,
}

impl Dir {
    fn word(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Out => "out",
            Self::InOut => "inout",
        }
    }
}

struct Block {
    name: String,
    module: String,
    family: String,
    /// The instance's `connect_rule` property.
    rule: Option<String>,
    language: String,
    sources: Vec<String>,
}

/// Plan the `d_cosim` instances and converters of one sheet. `None` when it has no block.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_sheet(
    schematic: &Schematic,
    graph: &ConnectivityGraph,
    ignore_modes: &[InstanceIgnoreMode],
    resolver: &dyn SymbolResolver,
    families: &BTreeMap<String, LogicFamily>,
    rules: &[ConnectRule],
    sheet: &str,
    top: bool,
    report: &mut CosimReport,
) -> Result<Option<SheetCosim>, NetlistError> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut handled = BTreeSet::new();
    let mut uses: Vec<PinUse> = Vec::new();
    // Bits that something other than a block or an XSPICE device touches.
    let mut analog: BTreeSet<String> = BTreeSet::new();
    // Bits a voltage source drives.
    let mut sourced: BTreeSet<String> = BTreeSet::new();
    // How many device pins touch each bit, and each block input to check for an open end.
    let mut pins_on: BTreeMap<String, usize> = BTreeMap::new();
    let mut open_check: Vec<(String, String, Vec<Option<String>>)> = Vec::new();
    let mut bit_count = 0usize;

    // Most sheets have no blocks; leave them exactly as they were.
    let any_block = schematic.instances.iter().enumerate().any(|(idx, inst)| {
        ignore_modes.get(idx).copied().unwrap_or_default() == InstanceIgnoreMode::Emit
            && ferroschem_core::resolve_instance_symbol(inst, resolver)
                .is_some_and(|sym| is_cosim_block(inst, sym))
    });
    if !any_block {
        return Ok(None);
    }

    for (idx, inst) in schematic.instances.iter().enumerate() {
        if ignore_modes.get(idx).copied().unwrap_or_default() != InstanceIgnoreMode::Emit {
            continue;
        }
        let Some(sym) = ferroschem_core::resolve_instance_symbol(inst, resolver) else {
            continue;
        };
        if SymbolRole::classify(sym) != SymbolRole::Device {
            continue;
        }
        let block_here = is_cosim_block(inst, sym);
        let xspice = inst
            .instance_name()
            .is_some_and(|n| n.trim_start().starts_with(['A', 'a']));
        let block_index = blocks.len();
        for (pin_index, pin) in sym.pins.iter().enumerate() {
            // The supply pins of a block's layout are not in its code.
            if is_pin_spice_ignored(pin) || (block_here && is_pin_verilog_ignored(pin)) {
                continue;
            }
            let net = graph.net_for_pin(idx, pin_index);
            let width = expand_bits(&pin.name).len().max(1);
            let bits: Vec<Option<String>> = match net {
                None => vec![None; width],
                Some(raw) => {
                    let mut items = expand_bits(raw.strip_prefix('#').unwrap_or(raw));
                    if items.len() == 1 && width > 1 {
                        items = vec![items.first().cloned().unwrap_or_default(); width];
                    }
                    // Only a block's pins must match bit for bit; other devices may be
                    // vectorized instances whose nets are wider than the pin.
                    if block_here && items.len() != width {
                        return Err(NetlistError::BusWidthMismatch {
                            instance: inst.instance_name().unwrap_or("?").to_owned(),
                            pin: pin.name.clone(),
                            expected: width,
                            actual: items.len(),
                        });
                    }
                    items.into_iter().map(Some).collect()
                }
            };
            if block_here {
                bit_count = bit_count.saturating_add(bits.len());
            }
            if bit_count > MAX_COSIM_BITS {
                return Err(NetlistError::LimitExceeded {
                    limit: MAX_COSIM_BITS,
                    actual: bit_count,
                });
            }
            for bit in bits.iter().flatten() {
                *pins_on.entry(bit.clone()).or_insert(0) += 1;
            }
            // An output left open is fine; an input or inout left open reads as unknown.
            if block_here && pin.dir != PinDirection::Out {
                let owner = inst.instance_name().unwrap_or("?").trim().to_owned();
                open_check.push((owner, pin.name.clone(), bits.clone()));
            }
            if block_here {
                let dir = match pin.dir {
                    PinDirection::In => Dir::In,
                    PinDirection::Out => Dir::Out,
                    _ => Dir::InOut,
                };
                uses.push(PinUse {
                    block: block_index,
                    pin: pin.name.clone(),
                    dir,
                    bits,
                });
            } else if !xspice {
                if sym
                    .props
                    .get("type")
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("vsource"))
                {
                    sourced.extend(bits.iter().flatten().cloned());
                }
                analog.extend(bits.into_iter().flatten());
            }
        }
        if block_here {
            handled.insert(idx);
            let module = block_module(inst, sym);
            let family = inst
                .props
                .get("logic_family")
                .or_else(|| sym.props.get("logic_family"))
                .map(str::trim)
                .filter(|f| !f.is_empty())
                .unwrap_or(DEFAULT_LOGIC_FAMILY)
                .to_owned();
            let raw_name = inst.instance_name().unwrap_or("").trim();
            let name = if raw_name.is_empty() {
                format!("ferro_block{idx}")
            } else {
                raw_name.to_owned()
            };
            let language = sym
                .props
                .get("hdl_language")
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .unwrap_or("verilog")
                .to_ascii_lowercase();
            let sources = sym
                .props
                .get("hdl_sources")
                .map(|s| s.split_whitespace().map(ToOwned::to_owned).collect())
                .unwrap_or_default();
            let rule = inst
                .props
                .get("connect_rule")
                .map(str::trim)
                .filter(|r| !r.is_empty())
                .map(ToOwned::to_owned);
            blocks.push(Block {
                name,
                module,
                family,
                rule,
                language,
                sources,
            });
        }
    }
    if blocks.is_empty() {
        return Ok(None);
    }
    for port in &graph.ports {
        analog.extend(expand_bits(&port.name));
    }
    for net in graph.nets.values() {
        if net.is_global || net.global_kind.is_some() {
            analog.extend(expand_bits(&net.name));
        }
    }
    let ports: BTreeSet<String> = graph
        .ports
        .iter()
        .flat_map(|p| expand_bits(&p.name))
        .collect();
    for (owner, pin, bits) in &open_check {
        let open = bits.iter().any(|bit| match bit {
            None => true,
            Some(b) => pins_on.get(b).copied().unwrap_or(0) < 2 && !ports.contains(b),
        });
        if open {
            report.warnings.push(format!(
                "pin `{pin}` of Verilog or VHDL block `{owner}` in `{sheet}` is not connected"
            ));
        }
    }

    let mut lines = vec!["* Verilog and VHDL blocks (d_cosim) and their converters".to_owned()];
    let mut node_of: BTreeMap<String, String> = BTreeMap::new();
    let mut used_families: BTreeSet<(String, &'static str)> = BTreeSet::new();
    let mut taken: BTreeSet<String> = graph.nets.keys().map(|k| safe_node(k)).collect();
    let mut bridge_no = 0usize;
    let first_bridge = report.bridges.len();

    // Every bit that a block pin touches, and who touches it.
    let mut by_bit: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    for (use_index, pin_use) in uses.iter().enumerate() {
        for (bit_index, bit) in pin_use.bits.iter().enumerate() {
            if let Some(b) = bit {
                by_bit
                    .entry(b.clone())
                    .or_default()
                    .push((use_index, bit_index));
            }
        }
    }

    for (bit, touches) in &by_bit {
        let outputs = touches
            .iter()
            .filter(|(u, _)| uses.get(*u).is_some_and(|p| p.dir == Dir::Out))
            .count();
        let has_inout = touches
            .iter()
            .any(|(u, _)| uses.get(*u).is_some_and(|p| p.dir == Dir::InOut));
        if outputs > 1 || (outputs > 0 && has_inout) {
            report.warnings.push(format!(
                "net `{bit}` in `{sheet}` is driven by more than one Verilog or VHDL output"
            ));
        }
        if !analog.contains(bit) {
            let node = unique(&safe_node(bit), &mut taken, bit);
            node_of.insert(bit.clone(), node.clone());
            if top {
                report.digital_nodes.push(DigitalNode {
                    node,
                    net: bit.clone(),
                });
            }
            continue;
        }
        let node = unique(&format!("{}_d", safe_node(bit)), &mut taken, bit);
        node_of.insert(bit.clone(), node.clone());
        if top {
            report.digital_nodes.push(DigitalNode {
                node: node.clone(),
                net: bit.clone(),
            });
        }
        // The converter's analog side. A name that cannot stand inside `[ ]` gets a
        // zero-volt link to a plain alias.
        let analog_node = if safe_node(bit) == *bit {
            bit.clone()
        } else {
            let alias = unique(&format!("{}_a", safe_node(bit)), &mut taken, bit);
            lines.push(format!("Vferro_link{bridge_no} {bit} {alias} 0"));
            alias
        };
        let (first_use, _) = touches.first().copied().unwrap_or((0, 0));
        let Some(pin_use) = uses.get(first_use) else {
            continue;
        };
        let Some(block) = blocks.get(pin_use.block) else {
            continue;
        };
        let driver = touches
            .iter()
            .filter_map(|(u, _)| uses.get(*u))
            .find(|p| p.dir == Dir::Out)
            .or_else(|| {
                touches
                    .iter()
                    .filter_map(|(u, _)| uses.get(*u))
                    .find(|p| p.dir == Dir::InOut)
            })
            .unwrap_or(pin_use);
        let driver_block = blocks.get(driver.block).unwrap_or(block);
        let choice = cosim_rules::choose(
            rules,
            &driver_block.name,
            driver_block.rule.as_deref(),
            &driver_block.family,
            bit,
            driver.dir.word(),
            &mut report.warnings,
        );
        cosim_rules::check_family(
            &choice.family,
            families,
            DEFAULT_LOGIC_FAMILY,
            &mut report.warnings,
        );
        if (outputs > 0 || has_inout) && sourced.contains(bit) {
            report.warnings.push(format!(
                "net `{bit}` in `{sheet}` is driven by a Verilog or VHDL output and by a voltage source"
            ));
        }
        let family_name = family_key(&choice.family, families);
        let (element, line) = if has_inout {
            (
                "bidi_bridge",
                format!(
                    "Aferro_bidi{bridge_no} [{analog_node}] [{node}] null ferro_bidi_{}",
                    safe_ident(&family_name)
                ),
            )
        } else if outputs > 0 {
            (
                "dac_bridge",
                format!(
                    "Aferro_dac{bridge_no} [{node}] [{analog_node}] ferro_dac_{}",
                    safe_ident(&family_name)
                ),
            )
        } else {
            (
                "adc_bridge",
                format!(
                    "Aferro_adc{bridge_no} [{analog_node}] [{node}] ferro_adc_{}",
                    safe_ident(&family_name)
                ),
            )
        };
        bridge_no += 1;
        lines.push(line);
        used_families.insert((family_name.clone(), element));
        report.bridges.push(InsertedBridge {
            sheet: sheet.to_owned(),
            net: bit.clone(),
            instance: driver_block.name.clone(),
            pin: driver.pin.clone(),
            direction: driver.dir.word().to_owned(),
            family: family_name,
            element: element.to_owned(),
            rule: choice.rule,
        });
    }

    // The blocks themselves.
    let mut modules_here: Vec<String> = Vec::new();
    for (block_index, block) in blocks.iter().enumerate() {
        let mut lists: [Vec<String>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        let mut ports: [Vec<(String, usize)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        for pin_use in uses.iter().filter(|p| p.block == block_index) {
            let slot = match pin_use.dir {
                Dir::In => 0,
                Dir::Out => 1,
                Dir::InOut => 2,
            };
            if let Some(list) = ports.get_mut(slot) {
                let base = pin_use.pin.split('[').next().unwrap_or(&pin_use.pin).trim();
                list.push((base.to_owned(), pin_use.bits.len()));
            }
            for (bit_index, bit) in pin_use.bits.iter().enumerate() {
                let node = match bit.as_ref().and_then(|b| node_of.get(b)) {
                    Some(node) => node.clone(),
                    None => {
                        report.warnings.push(format!(
                            "pin `{}` of `{}` in `{sheet}` is not connected",
                            pin_use.pin, block.name
                        ));
                        let stub = format!(
                            "ferro_nc_{}_{}_{bit_index}",
                            safe_ident(&block.name),
                            safe_ident(&pin_use.pin)
                        );
                        unique(&stub, &mut taken, &stub)
                    }
                };
                if let Some(list) = lists.get_mut(slot) {
                    list.push(node);
                }
            }
        }
        let render = |items: &Vec<String>| {
            if items.is_empty() {
                "null".to_owned()
            } else {
                format!("[{}]", items.join(" "))
            }
        };
        let [ins, outs, inouts] = &lists;
        let plain = |name: &str| {
            !name.is_empty()
                && !name.contains([',', ':', '='])
                && !name.chars().any(char::is_whitespace)
        };
        if plain(&block.module) && ports.iter().flatten().all(|(name, _)| plain(name)) {
            let [p_in, p_out, p_inout] = &ports;
            lines.push(format!(
                "{COSIM_PORTS_COMMENT}{} in={} out={} inout={}",
                block.module,
                port_list_text(p_in),
                port_list_text(p_out),
                port_list_text(p_inout)
            ));
        }
        let prefix = if block.name.starts_with(['A', 'a']) {
            ""
        } else {
            "A"
        };
        lines.push(format!(
            "{prefix}{} {} {} {} ferro_cosim_{}",
            block.name,
            render(ins),
            render(outs),
            render(inouts),
            safe_ident(&block.module)
        ));
        report.blocks.push(CosimBlockUse {
            sheet: sheet.to_owned(),
            instance: block.name.clone(),
            module: block.module.clone(),
            language: block.language.clone(),
            sources: block.sources.clone(),
        });
        if !modules_here.contains(&block.module) {
            modules_here.push(block.module.clone());
        }
        if !report.modules.contains(&block.module) {
            report.modules.push(block.module.clone());
        }
    }

    for module in &modules_here {
        lines.push(format!(
            ".model ferro_cosim_{} d_cosim simulation=\"{COSIM_PLACEHOLDER}{module}\"",
            safe_ident(module)
        ));
    }
    for (family_name, element) in &used_families {
        let levels = families.get(family_name).cloned().unwrap_or_default();
        let ident = safe_ident(family_name);
        lines.push(match *element {
            "adc_bridge" => format!(
                ".model ferro_adc_{ident} adc_bridge(in_low={} in_high={})",
                levels.in_low, levels.in_high
            ),
            "dac_bridge" => format!(
                ".model ferro_dac_{ident} dac_bridge(out_low={} out_high={} t_rise={} t_fall={})",
                levels.out_low, levels.out_high, levels.rise, levels.fall
            ),
            _ => format!(
                ".model ferro_bidi_{ident} bidi_bridge(in_low={} in_high={} out_low={} out_high={} t_rise={} t_fall={})",
                levels.in_low,
                levels.in_high,
                levels.out_low,
                levels.out_high,
                levels.rise,
                levels.fall
            ),
        });
    }
    let added = report.bridges.get(first_bridge..).unwrap_or(&[]);
    if !added.is_empty() {
        let clean = |text: &str| -> String {
            text.chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect()
        };
        let mut summary = vec![format!(
            "* Converters FerroSchem added here ({}): net, block pin, direction, family, element",
            added.len()
        )];
        for bridge in added {
            let rule = if bridge.rule.is_empty() {
                String::new()
            } else {
                format!(", rule {}", clean(&bridge.rule))
            };
            summary.push(format!(
                "*   {}: {}.{} ({}), {}, {}{rule}",
                clean(&bridge.net),
                clean(&bridge.instance),
                clean(&bridge.pin),
                bridge.direction,
                clean(&bridge.family),
                bridge.element
            ));
        }
        let at = lines.len().min(1);
        lines.splice(at..at, summary);
    }
    Ok(Some(SheetCosim { handled, lines }))
}

/// The family a block asks for, or the default one when the project does not define it.
fn family_key(wanted: &str, families: &BTreeMap<String, LogicFamily>) -> String {
    if families.contains_key(wanted) {
        wanted.to_owned()
    } else {
        DEFAULT_LOGIC_FAMILY.to_owned()
    }
}

fn expand_bits(raw: &str) -> Vec<String> {
    match expand_label(raw) {
        Ok(exp) if !exp.is_empty() => exp.items,
        _ => vec![raw.trim().to_owned()],
    }
}

/// The module that the block `inst` stands for.
pub(crate) fn block_module(inst: &Instance, sym: &Symbol) -> String {
    let named = sym.props.get("hdl_module").map(str::trim);
    let named = named.filter(|m| !m.is_empty());
    named.map_or_else(|| cell_stem(&inst.symbol), ToOwned::to_owned)
}

fn cell_stem(symbol: &str) -> String {
    let base = symbol.rsplit(['/', '\\']).next().unwrap_or(symbol);
    base.split('.').next().unwrap_or(base).to_owned()
}

/// A node name that ngspice reads inside `[ ]`: letters, digits, `_` and `.` only.
fn safe_node(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    while out.ends_with('_') && out.len() > 1 && name.ends_with(']') {
        out.pop();
    }
    if out.is_empty() {
        out.push('n');
    }
    out
}

fn safe_ident(name: &str) -> String {
    safe_node(name).replace('.', "_")
}

/// `wanted`, or `wanted_2`, `wanted_3`... when another net already uses it. `owner` may keep its
/// own name.
fn unique(wanted: &str, taken: &mut BTreeSet<String>, owner: &str) -> String {
    if wanted == owner {
        taken.insert(wanted.to_owned());
        return wanted.to_owned();
    }
    if taken.insert(wanted.to_owned()) {
        return wanted.to_owned();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{wanted}_{n}");
        if taken.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_found_and_replaced() {
        let deck = ".model a d_cosim simulation=\"ferro-cosim:counter\"\n\
                    .model b d_cosim simulation=\"ferro-cosim:ram\"\n";
        assert_eq!(cosim_placeholder_modules(deck), vec!["counter", "ram"]);
        let done = replace_cosim_placeholders(deck, |m| {
            (m == "counter" || m == "ram").then(|| format!("simulation=\"/c/{m}.so\""))
        });
        assert_eq!(
            done.as_deref(),
            Ok(".model a d_cosim simulation=\"/c/counter.so\"\n\
                .model b d_cosim simulation=\"/c/ram.so\"\n")
        );
        let missing = replace_cosim_placeholders(deck, |_| None);
        assert_eq!(missing, Err("counter".to_owned()));
    }

    #[test]
    fn bus_bits_become_plain_node_names() {
        assert_eq!(safe_node("q[3]"), "q_3");
        assert_eq!(safe_node("clk"), "clk");
        assert_eq!(safe_node("a.b"), "a.b");
        let mut taken: BTreeSet<String> = ["q_3".to_owned()].into_iter().collect();
        assert_eq!(unique("q_3", &mut taken, "q[3]"), "q_3_2");
    }
}
