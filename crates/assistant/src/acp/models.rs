// SPDX-License-Identifier: GPL-3.0-or-later
//! The models a coding assistant offers, and switching between them.
//!
//! Assistants announce their models in one of two forms, both read here:
//!
//! - **Session settings** (the current form): the `session/new` result carries
//!   `configOptions`, a list of settings. The one whose `category` is `"model"`
//!   (or, failing that, whose `id` is `"model"`) is a select: its
//!   `currentValue` is the model in use and its `options` are the choices,
//!   either plain `{value, name}` entries or groups of them. A change is
//!   requested with `session/set_config_option`, and the assistant announces
//!   later changes with a `config_option_update`.
//! - **Model list** (an older form some assistants still send): the result
//!   carries `models: {availableModels: [{modelId, name}], currentModelId}`,
//!   and a change is requested with `session/set_model`.
//!
//! Everything read here comes from another program, so lists and labels are
//! capped and clipped like the rest of the protocol.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::{AcpEvent, MAX_LABEL_CHARS, clip};

/// Most models kept from one announcement.
pub const MAX_MODELS: usize = 500;

/// One model the assistant offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentModel {
    /// The value sent back to pick it.
    pub id: String,
    /// The name to show; the id when the assistant gave none.
    pub name: String,
}

/// How the assistant takes a model change, from the form it announced.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Switch {
    ConfigOption { config_id: String },
    ModelList,
}

/// What the client knows about the assistant's models.
#[derive(Debug, Default)]
pub(super) struct ModelState {
    switch: Option<Switch>,
    models: Vec<AgentModel>,
    pub(super) current: Option<String>,
    /// A model picked before the session opened, tried once it has.
    pub(super) pending_pick: Option<String>,
}

impl ModelState {
    /// Read the models from a `session/new` (or `session/load`) result.
    /// Returns `true` when it offered any.
    pub(super) fn read_session_result(&mut self, result: &Value) -> bool {
        if result
            .get("configOptions")
            .is_some_and(|options| self.read_config_options(options))
        {
            return true;
        }
        self.read_model_list(result.get("models"))
    }

    /// Read the model setting from a `configOptions` list. Returns `true`
    /// when the list has one with at least one choice.
    pub(super) fn read_config_options(&mut self, options: &Value) -> bool {
        let Some(list) = options.as_array() else {
            return false;
        };
        let text = |o: &Value, key: &str| o.get(key).and_then(Value::as_str).map(str::to_owned);
        let Some(option) = list
            .iter()
            .find(|o| text(o, "category").as_deref() == Some("model"))
            .or_else(|| {
                list.iter()
                    .find(|o| text(o, "id").as_deref() == Some("model"))
            })
        else {
            return false;
        };
        let Some(config_id) = text(option, "id").filter(|id| !id.trim().is_empty()) else {
            return false;
        };
        let mut models = Vec::new();
        collect_choices(
            option.get("options"),
            true,
            &mut models,
            &mut BTreeSet::new(),
        );
        if models.is_empty() {
            return false;
        }
        self.switch = Some(Switch::ConfigOption {
            config_id: clip(&config_id, MAX_LABEL_CHARS),
        });
        self.current = text(option, "currentValue").map(|c| clip(&c, MAX_LABEL_CHARS));
        self.models = models;
        true
    }

    /// Read the older `models` object. Returns `true` when it lists any.
    fn read_model_list(&mut self, models: Option<&Value>) -> bool {
        let Some(models) = models else {
            return false;
        };
        let mut seen = BTreeSet::new();
        let list: Vec<AgentModel> = models
            .get("availableModels")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|m| model(m, "modelId", &mut seen))
            .take(MAX_MODELS)
            .collect();
        if list.is_empty() {
            return false;
        }
        self.switch = Some(Switch::ModelList);
        self.current = models
            .get("currentModelId")
            .and_then(Value::as_str)
            .map(|c| clip(c, MAX_LABEL_CHARS));
        self.models = list;
        true
    }

    /// Method and parameters that ask the assistant to use `model_id`.
    pub(super) fn switch_request(
        &self,
        session_id: &str,
        model_id: &str,
    ) -> Result<(&'static str, Value), String> {
        let Some(switch) = &self.switch else {
            return Err("the assistant offers no choice of model".to_owned());
        };
        if !self.models.iter().any(|m| m.id == model_id) {
            return Err(format!(
                "the assistant does not offer the model `{}`",
                clip(model_id, MAX_LABEL_CHARS)
            ));
        }
        Ok(match switch {
            Switch::ConfigOption { config_id } => (
                "session/set_config_option",
                json!({ "sessionId": session_id, "configId": config_id, "value": model_id }),
            ),
            Switch::ModelList => (
                "session/set_model",
                json!({ "sessionId": session_id, "modelId": model_id }),
            ),
        })
    }

    /// Note a switch the assistant accepted. A `session/set_config_option`
    /// answer holds the whole new list; a `session/set_model` answer holds
    /// nothing, so the requested model becomes the current one.
    pub(super) fn switched(&mut self, model_id: String, result: &Value) {
        let read = result
            .get("configOptions")
            .is_some_and(|options| self.read_config_options(options));
        if !read {
            self.current = Some(model_id);
        }
    }

    /// The models as an event for the panel.
    pub(super) fn event(&self) -> AcpEvent {
        AcpEvent::ModelsOffered {
            current: self.current.clone(),
            models: self.models.clone(),
        }
    }
}

/// Add the choices of a select to `out`: plain `{value, name}` entries, or,
/// at the top level only, groups `{group, name, options}` of them.
fn collect_choices(
    options: Option<&Value>,
    top: bool,
    out: &mut Vec<AgentModel>,
    seen: &mut BTreeSet<String>,
) {
    for entry in options.and_then(Value::as_array).into_iter().flatten() {
        if out.len() >= MAX_MODELS {
            return;
        }
        if entry.get("value").is_some() {
            out.extend(model(entry, "value", seen));
        } else if top {
            collect_choices(entry.get("options"), false, out, seen);
        }
    }
}

/// One model from `entry`, its id under `id_key`; `None` without an id or
/// for an id already seen.
fn model(entry: &Value, id_key: &str, seen: &mut BTreeSet<String>) -> Option<AgentModel> {
    let id = clip(entry.get(id_key)?.as_str()?, MAX_LABEL_CHARS);
    if id.trim().is_empty() || !seen.insert(id.clone()) {
        return None;
    }
    let name = entry
        .get("name")
        .and_then(Value::as_str)
        .map(|n| clip(n, MAX_LABEL_CHARS))
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| id.clone());
    Some(AgentModel { id, name })
}
