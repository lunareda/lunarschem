// SPDX-License-Identifier: GPL-3.0-or-later
//! Asking `lunarschem-cli serve` from the page it gave.

use serde_json::Value;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use super::answers::NO_ANSWER;
use super::{AnswerBox, Ask};

#[wasm_bindgen(inline_js = r#"
export function js_served_key() {
  const mark = window.lunarschemServe;
  return mark && typeof mark.key === "string" ? mark.key : "";
}

export async function js_served_ask(url, key, body) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 120000);
  try {
    const resp = await fetch(url, {
      method: "POST",
      headers: { "Content-Type": "application/json", "Authorization": "Bearer " + key },
      body,
      cache: "no-store",
      signal: controller.signal,
    });
    const text = await resp.text();
    if (resp.ok) {
      return text;
    }
    if (resp.status === 401) {
      throw "the key has changed since this page was opened. Open the new link.";
    }
    let message = "the computer answered " + resp.status;
    try {
      message = JSON.parse(text).error || message;
    } catch (_err) {}
    throw message;
  } catch (err) {
    throw typeof err === "string" ? err : "";
  } finally {
    clearTimeout(timer);
  }
}
"#)]
extern "C" {
    fn js_served_key() -> String;
    fn js_served_ask(url: String, key: String, body: String) -> js_sys::Promise;
}

/// The page's address and the key, when `serve` gave the page.
pub(super) fn page_mark() -> Option<(String, String)> {
    let key = js_served_key();
    if key.is_empty() {
        return None;
    }
    let origin = web_sys::window()?.location().origin().ok()?;
    Some((origin, key))
}

pub(super) fn post(url: String, key: String, body: Value, ask: Ask, answers: AnswerBox) {
    let promise = js_served_ask(url, key, body.to_string());
    spawn_local(async move {
        let answer = match JsFuture::from(promise).await {
            Ok(text) => serde_json::from_str(&text.as_string().unwrap_or_default())
                .map_err(|e| format!("the answer does not read: {e}")),
            Err(why) => Err(why
                .as_string()
                .filter(|why| !why.is_empty())
                .unwrap_or_else(|| NO_ANSWER.to_owned())),
        };
        answers.put(ask, answer);
    });
}
