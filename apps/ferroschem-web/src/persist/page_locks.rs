// SPDX-License-Identifier: GPL-3.0-or-later
//! Locks that show which pages of the app still run. The browser lets go of a page's locks when it
//! is closed, reloaded or crashes, so whoever gets one knows that its page is gone.
//!
//! `web-sys` has the Web Locks API only behind an unstable flag, so it is called by name.

use js_sys::{Function, Object, Promise, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// Hold the lock of `page` for as long as this page runs. Returns `false` when another page holds
/// it. A browser without locks answers `true`: work shown twice is better than work lost.
pub(crate) async fn hold(page: &str) -> bool {
    match request(page) {
        Ok(answer) => JsFuture::from(answer)
            .await
            .map_or(true, |got| got.is_truthy()),
        Err(_) => true,
    }
}

/// A promise of whether the lock was free.
fn request(page: &str) -> Result<Promise, JsValue> {
    let window = web_sys::window().ok_or(JsValue::NULL)?;
    let locks = Reflect::get(&window.navigator(), &JsValue::from_str("locks"))?;
    let request: Function = Reflect::get(&locks, &JsValue::from_str("request"))?.dyn_into()?;
    let options = Object::new();
    Reflect::set(&options, &JsValue::from_str("ifAvailable"), &JsValue::TRUE)?;
    let name = JsValue::from_str(&format!("ferroschem-page-{page}"));

    let mut settle: Option<(Function, Function)> = None;
    let answer = Promise::new(&mut |resolve, reject| settle = Some((resolve, reject)));
    let (resolve, reject) = settle.ok_or(JsValue::NULL)?;
    // The lock is held until the promise returned here settles, which it never does.
    let granted = Closure::once_into_js(move |lock: JsValue| -> JsValue {
        let free = !lock.is_null() && !lock.is_undefined();
        let _ = resolve.call1(&JsValue::NULL, &JsValue::from_bool(free));
        if free {
            Promise::new(&mut |_, _| {}).into()
        } else {
            JsValue::UNDEFINED
        }
    });
    let held: Promise = request
        .call3(&locks, &name, &options, &granted)?
        .dyn_into()?;
    // Refused altogether, as in some private windows.
    let refused = Closure::once(move |err: JsValue| {
        let _ = reject.call1(&JsValue::NULL, &err);
    });
    let _ = held.catch(&refused);
    // It may be called for as long as the lock is held, which is as long as the page runs.
    refused.forget();
    Ok(answer)
}
