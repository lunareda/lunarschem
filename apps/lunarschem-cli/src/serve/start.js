// SPDX-License-Identifier: GPL-3.0-or-later
// Added to the web app's page by `lunarschem-cli serve`. It takes the key out of the link, asks for
// it when there is none that works, and leaves it in window.lunarschemServe for the app.
(() => {
  const STORE = "lunarschem.serve.key";
  const stored = () => {
    try {
      return localStorage.getItem(STORE) || "";
    } catch (_err) {
      return "";
    }
  };
  const keep = (key) => {
    try {
      localStorage.setItem(STORE, key);
    } catch (_err) {
      // The key then lasts until the page is closed.
    }
  };

  let key = stored();
  const match = /[#&]key=([A-Za-z0-9_-]+)/.exec(window.location.hash);
  if (match) {
    key = match[1];
    history.replaceState(null, "", window.location.pathname);
  }

  // "ok", "key" (a wrong or missing key) or "gone" (no answer).
  async function check() {
    if (!key) {
      return "key";
    }
    try {
      const resp = await fetch("./v1/workspace/hello", {
        method: "POST",
        headers: { Authorization: "Bearer " + key },
        cache: "no-store",
      });
      return resp.ok ? "ok" : resp.status === 401 ? "key" : "gone";
    } catch (_err) {
      return "gone";
    }
  }

  function ask(message) {
    return new Promise((resolve) => {
      const form = document.createElement("form");
      form.style.cssText =
        "position:fixed;inset:0;z-index:20;display:flex;flex-direction:column;align-items:center;" +
        "justify-content:center;gap:14px;padding:24px;background:#161a22;text-align:center;font-size:15px";
      const text = document.createElement("label");
      text.htmlFor = "serve_key";
      text.textContent = message;
      text.style.maxWidth = "420px";
      const input = document.createElement("input");
      input.id = "serve_key";
      input.type = "password";
      input.autocomplete = "off";
      const button = document.createElement("button");
      button.textContent = "Open";
      for (const el of [input, button]) {
        el.style.cssText =
          "font-size:16px;padding:10px 14px;border-radius:6px;border:1px solid #323b4d;" +
          "background:#1f2530;color:#e6edf3;width:min(320px,80vw);box-sizing:border-box";
      }
      form.append(text, input, button);
      form.addEventListener("submit", (event) => {
        event.preventDefault();
        const typed = input.value.trim();
        form.remove();
        // A pasted link works too.
        const link = /[#&]key=([A-Za-z0-9_-]+)/.exec(typed);
        resolve(link ? link[1] : typed);
      });
      document.body.append(form);
      input.focus();
    });
  }

  async function connect() {
    if (document.readyState === "loading") {
      await new Promise((done) => document.addEventListener("DOMContentLoaded", done));
    }
    for (;;) {
      const state = await check();
      if (state === "ok") {
        keep(key);
        window.lunarschemServe.key = key;
        return;
      }
      if (state === "gone") {
        throw new Error("the computer that serves this page does not answer. Reload to try again.");
      }
      key = await ask(
        "Enter the key that lunarschem-cli serve printed on your computer, or paste its whole link."
      );
    }
  }

  window.lunarschemServe = { key: "", ready: null };
  window.lunarschemServe.ready = connect();
  // Handled where the page waits for it.
  window.lunarschemServe.ready.catch(() => {});

  // An app kept for offline use by another server at this address must not answer for this one.
  if ("serviceWorker" in navigator) {
    navigator.serviceWorker
      .getRegistrations()
      .then((all) => all.forEach((one) => one.unregister()))
      .catch(() => {});
  }
})();
