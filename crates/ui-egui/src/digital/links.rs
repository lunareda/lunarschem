// SPDX-License-Identifier: GPL-3.0-or-later
//! A signal in its source, in the waveforms and in the finished layout, and from each to the others.

use egui::Ui;
use serde_json::{Value, json};

use crate::app::FerroSchemUi;
use crate::app::file_tabs::{FileTab, FileTabKind};
use crate::components::select::Select;
use crate::components::toast::Severity;
use crate::digital::assist::line_column;

/// What a click in a finished layout was on.
#[derive(Debug, Clone, Default)]
pub(crate) struct NamedInLayout {
    /// The file of the layout.
    layout: String,
    pub(crate) text: String,
    /// The source and line that declare the net.
    pub(crate) source: Option<(String, u32)>,
}

impl FerroSchemUi {
    /// What the name at the character `index` of the source `tab` is called, and the module it is in. `of`
    /// says where: in a `top`, or which of the `signals` of a waveform.
    fn paths_of(&mut self, tab: u64, index: usize, of: &Value) -> Result<Value, String> {
        let file = self.source_file(tab).ok_or("the source is closed")?;
        let place = line_column(&file.text, index);
        let mut params = self.name_params(tab, place).ok_or("the source is closed")?;
        for (key, value) in of.as_object().into_iter().flatten() {
            params[key.as_str()] = value.clone();
        }
        let found = self.session.execute("hdl.path.list", &params);
        found.map_err(|e| {
            let text = e.to_string();
            let plain = text.strip_prefix("invalid parameters: ");
            plain.unwrap_or(&text).to_owned()
        })
    }

    fn texts_of(found: &Value) -> Vec<String> {
        let names = found.as_array().into_iter().flatten();
        names
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect()
    }

    /// Mark the wires and cells of the name at `index` in the layout made last, which comes to the front.
    pub(crate) fn show_name_in_layout(&mut self, tab: u64, index: usize) {
        if let Err(note) = self.try_name_in_layout(tab, index) {
            self.digital.editor_note = note;
        }
    }

    fn try_name_in_layout(&mut self, tab: u64, index: usize) -> Result<(), String> {
        self.refresh_hdl_modules();
        self.recall_layout_report();
        if self.made_layout().is_none() {
            // Not of the module chosen in the panel, so perhaps of the one pointed at.
            self.digital.refresh_outlines();
            let chosen = self.digital.layout.top.clone();
            self.digital.layout.top = self.module_at(tab, index);
            self.recall_layout_report();
            if self.made_layout().is_none() {
                self.digital.layout.top = chosen;
            }
        }
        let made = self.made_layout();
        let (top, file) = made.ok_or("There is no layout yet: make one in the Digital panel")?;
        let paths = self.paths_of(tab, index, &json!({ "top": top }))?;
        let name = paths["name"].as_str().unwrap_or_default().to_owned();
        let names = Self::texts_of(&paths["names"]);
        if names.is_empty() {
            return Err(format!("`{name}` is not part of the layout of {top}"));
        }
        let params = json!({ "layout": file, "names": names });
        let found = self.session.execute("hdl.layout.find", &params);
        let found = found.map_err(|e| e.to_string())?;
        let outlines: Vec<Vec<[f64; 2]>> =
            serde_json::from_value(found["outlines_um"].clone()).unwrap_or_default();
        if outlines.is_empty() {
            return Err(format!(
                "No wire of the layout is called `{name}`: synthesis put it into other logic"
            ));
        }
        self.open_layout_path(&file);
        self.settle_layouts();
        self.layout_checks.view.show_found(outlines);
        Ok(())
    }

    /// Add the signal at `index` to the waveforms opened last, which come to the front.
    pub(crate) fn show_name_in_waveforms(&mut self, tab: u64, index: usize) {
        if let Err(note) = self.try_name_in_waveforms(tab, index) {
            self.digital.editor_note = note;
        }
    }

    fn try_name_in_waveforms(&mut self, tab: u64, index: usize) -> Result<(), String> {
        let waves = self.file_tabs().iter().rev();
        let wave = waves
            .filter(|tab| matches!(tab.kind, FileTabKind::Waveforms(_)))
            .map(FileTab::id);
        let wave = wave.collect::<Vec<_>>().first().copied();
        let wave = wave.ok_or("There are no waveforms yet: run a testbench")?;
        let signals: Vec<String> = self
            .with_wave_file(wave, |ui| ui.digital_signals())
            .unwrap_or_default();
        if signals.is_empty() {
            return Err("These waveforms have no digital signals".to_owned());
        }
        let found = self.paths_of(tab, index, &json!({ "signals": signals }))?;
        let wanted = Self::texts_of(&found["signals"]);
        if wanted.is_empty() {
            let name = found["name"].as_str().unwrap_or_default();
            return Err(format!("`{name}` is not in the waveforms opened last"));
        }
        let _ = self.with_wave_file(wave, |ui| {
            for signal in &wanted {
                if !ui.waveform_ui.contains_trace(signal) {
                    ui.waveform_ui.add_trace_with_label(signal, None, true);
                }
            }
        });
        self.show_file_tab(wave);
        Ok(())
    }

    /// The digital signals of the waveforms being drawn.
    fn digital_signals(&self) -> Vec<String> {
        let plots = self
            .session
            .sim_dataset()
            .into_iter()
            .flat_map(|d| &d.plots);
        let traces = plots.flat_map(|plot| &plot.digital);
        traces
            .flat_map(|scope| scope.traces.iter().map(|trace| trace.name.clone()))
            .collect()
    }

    /// Open the source that declares `path`, a signal as a waveform or, below `top`, a layout has it.
    fn source_of(&mut self, path: &str, top: Option<&str>) -> Option<(String, u32)> {
        let mut params = json!({ "files": self.digital.files_param(), "path": path });
        if let Some(top) = top {
            params["top"] = json!(top);
        }
        let found = self.session.execute("hdl.path.find", &params).ok()?;
        let line = u32::try_from(found["line"].as_u64()?).ok()?;
        Some((found["path"].as_str()?.to_owned(), line))
    }

    /// Above digital waveforms: go to where one of the signals shown is declared.
    pub(crate) fn wave_sources(&mut self, ui: &mut Ui) -> Option<egui::Rect> {
        if !self.digital.has_sources() {
            return None;
        }
        let known = self.digital_signals();
        let mut options: Vec<(Option<String>, String)> = Vec::new();
        for trace in self.waveform_ui.panes.iter().flat_map(|pane| &pane.traces) {
            let is = |(value, _): &(Option<String>, String)| value.as_ref() == Some(&trace.expr);
            if known.contains(&trace.expr) && !options.iter().any(is) {
                options.push((Some(trace.expr.clone()), trace.expr.clone()));
            }
        }
        if options.is_empty() {
            return None;
        }
        let mut picked: Option<String> = None;
        let shown = Select::new("waveform.sources", &mut picked)
            .fallback_text("Show in Source...")
            .options(options)
            .width(170.0)
            .show(ui);
        if let Some(signal) = picked {
            match self.source_of(&signal, None) {
                Some((path, line)) => {
                    self.show_source_line(&path, line);
                }
                None => {
                    let text = format!("The declaration of {signal} is not in the sources");
                    self.toasts.push(Severity::Info, text);
                }
            }
        }
        Some(shown.response.rect)
    }

    /// Say what the net and the cell are that a click at `at` (micrometres) of the layout `file` was on.
    pub(crate) fn name_in_layout(&mut self, file: &str, at: (f64, f64), layer: Option<(i32, i32)>) {
        self.digital.in_layout = NamedInLayout::default();
        let mut params = json!({ "layout": file, "at": [at.0, at.1] });
        if let Some((layer, datatype)) = layer {
            params["layer"] = json!([layer, datatype]);
        }
        // Most layouts are not made from sources, and have no names beside them.
        let Ok(found) = self.session.execute("hdl.layout.at", &params) else {
            return;
        };
        let mut parts = Vec::new();
        let mut source = None;
        if let Some(net) = found["net"].as_str() {
            parts.push(format!("Net {net}"));
            source = self.source_of(net, found["top"].as_str());
        }
        if let (Some(name), Some(cell)) = (found["instance"].as_str(), found["cell"].as_str()) {
            parts.push(format!("Cell {name} ({cell})"));
        }
        self.digital.in_layout = NamedInLayout {
            layout: file.to_owned(),
            text: parts.join("   "),
            source,
        };
    }

    /// [`Self::name_in_layout`] for the layout `file`, while it is the one shown.
    pub(crate) fn named_in_layout(&self, file: Option<&str>) -> Option<&NamedInLayout> {
        let named = &self.digital.in_layout;
        (!named.text.is_empty() && file == Some(named.layout.as_str())).then_some(named)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::digital::actions::OpenedHdlFile;

    /// With two modules and none chosen, as after a restart, a layout made earlier was not found.
    #[test]
    fn the_layout_of_the_module_pointed_at_is_found() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("ferroschem_layout_of_{}", std::process::id()));
        let made = dir.join("layout/pwm");
        std::fs::create_dir_all(&made)?;
        let report = ferroschem_hdl::LayoutReport {
            top: "pwm".to_owned(),
            files: [("gds".to_owned(), "pwm.gds".to_owned())].into(),
            ..Default::default()
        };
        std::fs::write(made.join("layout.json"), json!(report).to_string())?;

        let mut ui = FerroSchemUi::new();
        let file = |name: &str| OpenedHdlFile {
            path: format!("{name}.v"),
            text: format!("module {name}(input clk);\nendmodule\n"),
            disk_path: Some(dir.join(format!("{name}.v")).to_string_lossy().into_owned()),
        };
        ui.deliver_hdl_files(vec![file("counter"), file("pwm")]);
        ui.open_source(1);
        let tab = ui.front_source().unwrap_or_default();
        ui.show_name_in_layout(tab, 18);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(ui.digital.layout.top.as_deref(), Some("pwm"));
        assert!(!ui.digital.editor_note.contains("no layout yet"));
        Ok(())
    }
}
