// SPDX-License-Identifier: GPL-3.0-or-later
//! Questions an assistant asks the user as a small form (`elicitation/create`
//! with mode `"form"`).
//!
//! LunarSchem announces `clientCapabilities.elicitation.form`, so an assistant
//! may ask a question with choices (OpenCode's `question` tool does) instead of
//! giving up on it. The request carries a `message` and a flat JSON schema,
//! `requestedSchema`: an object whose `properties` are the fields. Fields
//! understood here:
//!
//! - `string` with `oneOf: [{const, title, description}]` or `enum`: pick one;
//! - `array` whose `items` have `anyOf`/`oneOf` or `enum`: pick any number;
//! - `string` without choices: free text;
//! - `number` / `integer`: a number typed as text;
//! - `boolean`: a yes/no box.
//!
//! A form with any other field is declined at once, since the user could not
//! answer it. The answer is `{action: "accept", content: {...}}`, or
//! `{action: "decline"}` when the user skips the question, or
//! `{action: "cancel"}` when the turn is stopped.
//!
//! Everything read here comes from another program, so fields, choices and
//! labels are capped and clipped like the rest of the protocol.

use std::collections::BTreeMap;

use serde_json::{Map, Number, Value, json};

use super::{AcpEvent, AcpStep, MAX_LABEL_CHARS, clip, response};

/// Most fields kept from one form.
pub const MAX_FORM_FIELDS: usize = 16;
/// Most choices kept for one field.
pub const MAX_FORM_OPTIONS: usize = 32;
/// Longest question or field description kept, and longest text answer sent.
pub const MAX_FORM_TEXT_CHARS: usize = 4 * 1024;

/// One choice of a [`FormFieldKind::Choice`] field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormOption {
    /// The value sent back when it is picked.
    pub value: String,
    /// The text to show; the value when the assistant gave none.
    pub label: String,
    pub description: String,
}

/// What kind of answer a field takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormFieldKind {
    Text,
    /// A number, typed as text; `integer` allows whole numbers only.
    Number {
        integer: bool,
    },
    Boolean,
    /// One of `options`, or any number of them when `multiple`.
    Choice {
        options: Vec<FormOption>,
        multiple: bool,
    },
}

/// One field of a form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormField {
    pub key: String,
    /// The text to show; the key when the assistant gave no title.
    pub title: String,
    pub description: String,
    pub required: bool,
    pub kind: FormFieldKind,
}

/// The user's answer to one field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormValue {
    Text(String),
    /// A number as the user typed it; checked before it is sent.
    Number(String),
    Bool(bool),
    /// The picked choices of a field with one or more choices.
    Picked(Vec<String>),
}

/// How the user answered a form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormReply {
    /// Submitted, with a value for some or all fields.
    Accept(Vec<(String, FormValue)>),
    /// The user chose not to answer.
    Decline,
}

/// Forms waiting for the user: request key -> (request id, fields).
#[derive(Debug, Default)]
pub(super) struct FormState {
    open: BTreeMap<String, (Value, Vec<FormField>)>,
}

impl FormState {
    /// Read an `elicitation/create` request. A form the user can answer
    /// becomes an [`AcpEvent::FormRequested`]; any other is declined at once.
    pub(super) fn ask(&mut self, id: &Value, params: &Value, step: &mut AcpStep) {
        let Some(fields) = params.get("requestedSchema").and_then(read_fields) else {
            step.send.push(response(id, json!({ "action": "decline" })));
            return;
        };
        let message = params
            .get("message")
            .and_then(Value::as_str)
            .map_or_else(String::new, |m| clip(m, MAX_FORM_TEXT_CHARS));
        let request_key = clip(&id.to_string(), MAX_LABEL_CHARS);
        self.open
            .insert(request_key.clone(), (id.clone(), fields.clone()));
        step.events.push(AcpEvent::FormRequested {
            request_key,
            message,
            fields,
        });
    }

    /// The line answering form `request_key`, or `None` when it is not open or
    /// the answer does not fit its fields (a choice it did not offer, a number
    /// that is not one, an unknown field, a required field left out).
    pub(super) fn answer(&mut self, request_key: &str, reply: &FormReply) -> Option<String> {
        let (id, fields) = self.open.get(request_key)?;
        let result = match reply {
            FormReply::Decline => json!({ "action": "decline" }),
            FormReply::Accept(values) => {
                json!({ "action": "accept", "content": content(fields, values)? })
            }
        };
        let line = response(id, result);
        self.open.remove(request_key);
        Some(line)
    }

    /// "cancel" answers to every open form, for a stopped turn.
    pub(super) fn cancel_all(&mut self) -> Vec<String> {
        std::mem::take(&mut self.open)
            .into_values()
            .map(|(id, _)| response(&id, json!({ "action": "cancel" })))
            .collect()
    }
}

/// The fields of `schema`, or `None` when it has one the user could not answer.
fn read_fields(schema: &Value) -> Option<Vec<FormField>> {
    let properties = schema.get("properties")?.as_object()?;
    if properties.is_empty() || properties.len() > MAX_FORM_FIELDS {
        return None;
    }
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    properties
        .iter()
        .map(|(key, prop)| {
            let text = |k: &str, max: usize| {
                prop.get(k)
                    .and_then(Value::as_str)
                    .map(|t| clip(t, max))
                    .filter(|t| !t.trim().is_empty())
            };
            Some(FormField {
                key: clip(key, MAX_LABEL_CHARS),
                title: text("title", MAX_LABEL_CHARS).unwrap_or_else(|| clip(key, MAX_LABEL_CHARS)),
                description: text("description", MAX_FORM_TEXT_CHARS).unwrap_or_default(),
                required: required.contains(&key.as_str()),
                kind: read_kind(prop)?,
            })
        })
        .collect()
}

fn read_kind(prop: &Value) -> Option<FormFieldKind> {
    match prop.get("type").and_then(Value::as_str)? {
        "string" => Some(match read_options(prop) {
            Some(options) => FormFieldKind::Choice {
                options,
                multiple: false,
            },
            None => FormFieldKind::Text,
        }),
        "array" => Some(FormFieldKind::Choice {
            options: read_options(prop.get("items")?)?,
            multiple: true,
        }),
        "number" => Some(FormFieldKind::Number { integer: false }),
        "integer" => Some(FormFieldKind::Number { integer: true }),
        "boolean" => Some(FormFieldKind::Boolean),
        _ => None,
    }
}

/// The choices of a schema: titled `oneOf`/`anyOf` constants, else a plain
/// `enum` (named by `enumNames` when given).
fn read_options(schema: &Value) -> Option<Vec<FormOption>> {
    let label = |v: &Value| v.as_str().map(|t| clip(t, MAX_LABEL_CHARS));
    let titled = schema
        .get("oneOf")
        .or_else(|| schema.get("anyOf"))
        .and_then(Value::as_array);
    let options: Vec<FormOption> = if let Some(entries) = titled {
        entries
            .iter()
            .filter_map(|e| {
                let value = label(e.get("const")?)?;
                Some(FormOption {
                    label: e
                        .get("title")
                        .and_then(label)
                        .unwrap_or_else(|| value.clone()),
                    description: e
                        .get("description")
                        .and_then(Value::as_str)
                        .map(|t| clip(t, MAX_FORM_TEXT_CHARS))
                        .unwrap_or_default(),
                    value,
                })
            })
            .take(MAX_FORM_OPTIONS)
            .collect()
    } else {
        let values = schema.get("enum")?.as_array()?;
        let names = schema.get("enumNames").and_then(Value::as_array);
        values
            .iter()
            .enumerate()
            .filter_map(|(i, v)| {
                let value = label(v)?;
                let name = names.and_then(|n| n.get(i)).and_then(label);
                Some(FormOption {
                    label: name.unwrap_or_else(|| value.clone()),
                    description: String::new(),
                    value,
                })
            })
            .take(MAX_FORM_OPTIONS)
            .collect()
    };
    (!options.is_empty()).then_some(options)
}

/// The `content` of an accepted form, or `None` when `values` do not fit `fields`.
fn content(fields: &[FormField], values: &[(String, FormValue)]) -> Option<Value> {
    let mut out = Map::new();
    for (key, value) in values {
        let field = fields.iter().find(|f| f.key == *key)?;
        let json = match (&field.kind, value) {
            (FormFieldKind::Text, FormValue::Text(text)) => {
                Value::String(clip(text, MAX_FORM_TEXT_CHARS))
            }
            (FormFieldKind::Number { integer }, FormValue::Number(text)) => {
                Value::Number(number(text, *integer)?)
            }
            (FormFieldKind::Boolean, FormValue::Bool(b)) => Value::Bool(*b),
            (FormFieldKind::Choice { options, multiple }, FormValue::Picked(picked)) => {
                let offered = |p: &String| options.iter().any(|o| o.value == *p);
                if !picked.iter().all(offered) {
                    return None;
                }
                match (multiple, picked.as_slice()) {
                    (true, _) => json!(picked),
                    (false, [one]) => Value::String(one.clone()),
                    (false, []) => continue,
                    (false, _) => return None,
                }
            }
            _ => return None,
        };
        out.insert(key.clone(), json);
    }
    let missing = fields
        .iter()
        .any(|f| f.required && !out.contains_key(&f.key));
    (!missing).then_some(Value::Object(out))
}

fn number(text: &str, integer: bool) -> Option<Number> {
    let text = text.trim();
    if integer {
        return text.parse::<i64>().ok().map(Number::from);
    }
    text.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .and_then(Number::from_f64)
}
