// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL modules as schematic blocks: a symbol made from a module's
//! header, Descend from a block to its source, and runs that compile the open
//! schematic together with the Digital tab's files.

use std::collections::BTreeMap;

use lunarschem_engine::HdlBlock;
use serde_json::{Value, json};

use crate::app::LunarSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::components::panel::PanelId;
use crate::digital::state::DigitalRunStatus;
use crate::workspace::panel::default_subdir;
use crate::workspace::{NewFileKind, join_rel, normalize_path};

impl LunarSchemUi {
    /// The blocks on the open schematic that stand for Verilog or VHDL modules.
    #[must_use]
    pub fn hdl_blocks(&self) -> Vec<HdlBlock> {
        self.session.schematic_hdl_blocks()
    }

    /// Whether a check or run compiles the open schematic too. Unless the user
    /// chose, it does when the schematic has blocks and nothing that only SPICE knows.
    #[must_use]
    pub fn hdl_includes_schematic(&self) -> bool {
        // A schematic that was drawn from a source is that module once more.
        let drawn = |sheet: &lunarschem_core::Schematic| {
            sheet.props.get(lunarschem_engine::DRAWN_FROM).is_some()
        };
        let sheet = self.session.document.as_schematic();
        sheet.is_some()
            && self
                .digital
                .include_schematic
                .unwrap_or_else(|| !sheet.is_some_and(drawn) && self.session.schematic_is_digital())
    }

    /// The module "Make Symbol" uses: the one chosen, or the first that is not a
    /// testbench.
    #[must_use]
    pub fn hdl_symbol_module(&self) -> Option<String> {
        let modules = &self.digital.modules;
        self.digital
            .symbol_module
            .as_ref()
            .filter(|chosen| modules.iter().any(|m| &m.name == *chosen))
            .cloned()
            .or_else(|| {
                modules
                    .iter()
                    .find(|m| !m.testbench)
                    .map(|m| m.name.clone())
            })
    }

    /// Add `schematic: true` to run parameters when the schematic is compiled too.
    pub(crate) fn with_schematic(&self, mut params: Value) -> Value {
        if self.hdl_includes_schematic()
            && let Some(map) = params.as_object_mut()
        {
            map.insert("schematic".to_owned(), json!(true));
            let folder = self
                .source_path
                .as_deref()
                .and_then(|p| std::path::Path::new(p).parent())
                .map(|d| d.to_string_lossy().into_owned());
            if let Some(dir) = folder.filter(|d| !d.is_empty()) {
                map.insert("working_dir".to_owned(), json!(dir));
            }
        }
        params
    }

    /// Make a symbol from `module`'s header and start placing it on the schematic.
    ///
    /// The host saves `<module>.lsym` in the project, in `designs` when it has that folder; when there is none, or a
    /// symbol of that name is already known, the desktop asks where and the web page
    /// downloads it.
    pub fn make_hdl_symbol(&mut self, module: &str) {
        self.digital.status = match self.make_symbol_from(module, None) {
            Ok(summary) => DigitalRunStatus::Finished { summary, ok: true },
            Err(problem) => DigitalRunStatus::Failed(problem),
        };
    }

    /// See [`Self::make_hdl_symbol`]. `source` is the module's file when the project does not list
    /// it. Returns what to do next.
    pub(crate) fn make_symbol_from(
        &mut self,
        module: &str,
        source: Option<&str>,
    ) -> Result<String, String> {
        let file_name = lunarschem_hdl::hdl_symbol_file_name(module);
        let known = {
            use lunarschem_core::SymbolResolver;
            self.session.resolver().resolve_symbol(&file_name).is_some()
        };
        let mut params = json!({ "files": self.digital.files_param(), "module": module });
        if let Some(source) = source {
            params["sources"] = json!([source]);
        }
        // A finished layout of the module is on disk.
        self.lend_layout_tool_host();
        let made = self
            .session
            .execute("hdl.symbol.generate", &params)
            .map_err(|e| e.to_string())?;
        let text = made["lsym"].as_str().unwrap_or("").to_owned();
        let disk_path = if known || self.in_browser_only() {
            None
        } else {
            self.session.digital_folder().map(|dir| {
                // With the other symbols, where schematics find it.
                let root = self.workspace_ui.root.as_deref().map(normalize_path);
                let folder = if root == Some(normalize_path(&dir)) {
                    default_subdir(self, NewFileKind::Symbol)
                } else {
                    String::new()
                };
                format!("{dir}/{}", join_rel(&folder, &file_name))
            })
        };
        self.platform_requests
            .push(PlatformRequest::SaveBlockSymbol {
                name: file_name.clone(),
                disk_path,
                text,
            });
        let placing = self.session.document.as_schematic().is_some();
        let summary = if placing {
            format!("Made {file_name}; click on the schematic to place it")
        } else {
            format!("Made {file_name}; open a schematic to place it")
        };
        if placing {
            self.show_document_view();
            self.activate_component_placement(&file_name, &BTreeMap::new());
        }
        Ok(summary)
    }

    /// When `instance` is a block made from a Verilog or VHDL module, show its source
    /// in its tab and return `true`; the host reads the file when it is not
    /// open yet.
    pub fn open_hdl_block_source(&mut self, instance: &str) -> bool {
        let blocks = self.hdl_blocks();
        let Some(block) = blocks
            .into_iter()
            .find(|b| b.instance == instance)
            .or_else(|| self.drawn_part(instance))
        else {
            return false;
        };
        let line = block.line.unwrap_or(1);
        let Some(source) = block.sources.first().cloned() else {
            self.open_panel(PanelId::Digital);
            self.digital.status = DigitalRunStatus::Failed(format!(
                "The symbol of {instance} names no source file for {}",
                block.module
            ));
            return true;
        };
        if self.show_source_line(&source, line) {
            return true;
        }
        self.open_panel(PanelId::Digital);
        match self.session.digital_folder() {
            Some(dir) if !self.in_browser_only() => {
                self.digital.pending_reveal = Some((source, line));
                let include_dirs = self.session.project_config().digital.include_dirs.clone();
                self.platform_requests
                    .push(PlatformRequest::LoadHdlProject {
                        dir,
                        sources: block.sources,
                        include_dirs,
                    });
            }
            _ => {
                self.digital.status =
                    DigitalRunStatus::Failed(format!("Open {source} here to see {}", block.module));
            }
        }
        true
    }

    /// Whether the part at `index` stands for Verilog or VHDL.
    pub(crate) fn has_source(&self, index: usize) -> bool {
        let sheet = self.session.document.as_schematic();
        let part = sheet.and_then(|sheet| sheet.instances.get(index));
        let Some(name) = part.and_then(|part| part.instance_name()) else {
            return false;
        };
        self.drawn_part(name).is_some() || self.hdl_blocks().iter().any(|b| b.instance == name)
    }

    /// The line that the part `instance` of a drawn schematic stands for, as a block of its own.
    fn drawn_part(&self, instance: &str) -> Option<HdlBlock> {
        let sheet = self.session.document.as_schematic()?;
        let mut parts = sheet.instances.iter();
        let part = parts.find(|part| part.instance_name() == Some(instance))?;
        let (path, line) = part.props.get("hdl_src")?.rsplit_once(':')?;
        Some(HdlBlock {
            instance: instance.to_owned(),
            module: instance.to_owned(),
            language: lunarschem_hdl::HdlLanguage::from_path(path)?,
            sources: vec![path.to_owned()],
            line: line.parse().ok(),
        })
    }

    /// The selected instance, when it is the only thing selected and an HDL block.
    #[must_use]
    pub(crate) fn selected_hdl_block(&self) -> Option<String> {
        let sch = self.session.document.as_schematic()?;
        let selection = &self.session.selection;
        if selection.len() != 1 {
            return None;
        }
        let index = *selection.instances.first()?;
        let name = sch.instances.get(index)?.instance_name()?;
        self.has_source(index).then(|| name.to_owned())
    }
}
