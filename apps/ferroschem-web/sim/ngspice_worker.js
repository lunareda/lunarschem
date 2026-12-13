// SPDX-License-Identifier: GPL-3.0-or-later
// Lazy-loaded browser Web Worker driving isolated batch ngspice-wasm runs inside
// Emscripten MEMFS (with imported WebLibraryHost .lib/.mod files mounted).

"use strict";

const MAX_RAW_BYTES = 64 * 1024 * 1024;
let cachedFactoryPromise = null;

function ensureFactory() {
  if (cachedFactoryPromise) {
    return cachedFactoryPromise;
  }
  cachedFactoryPromise = Promise.resolve().then(() => {
    try {
      importScripts("./ngspice.js");
    } catch (err) {
      cachedFactoryPromise = null;
      const detail = err && err.message ? err.message : String(err);
      throw new Error(
        "ngspice-wasm runtime (./sim/ngspice.wasm) is not staged in this build (" +
          detail +
          "). Run `cargo xtask ngspice-wasm && cargo xtask web`, switch to Local Bridge (sim-bridge), or use Import waveforms."
      );
    }
    if (typeof createNgspice !== "function") {
      cachedFactoryPromise = null;
      throw new Error(
        "ngspice.js loaded without `createNgspice` factory. Rebuild via `cargo xtask ngspice-wasm`."
      );
    }
    return createNgspice;
  });
  return cachedFactoryPromise;
}

function sanitizeRelPath(raw) {
  if (typeof raw !== "string") return null;
  const cleaned = raw.replace(/\\/g, "/").replace(/^\/+/, "");
  const parts = [];
  for (const seg of cleaned.split("/")) {
    if (!seg || seg === ".") continue;
    if (seg === "..") return null;
    parts.push(seg);
  }
  return parts.length > 0 ? parts.join("/") : null;
}

function writeMemfsFile(fs, absPath, content) {
  const slash = absPath.lastIndexOf("/");
  if (slash > 0) {
    fs.mkdirTree(absPath.slice(0, slash));
  }
  fs.writeFile(absPath, content);
}

function mountModelFiles(fs, modelFiles) {
  if (!Array.isArray(modelFiles)) return;
  const claimedBasenames = new Set();
  for (const pair of modelFiles) {
    if (!Array.isArray(pair) || pair.length < 2) continue;
    const rel = sanitizeRelPath(pair[0]);
    const text = typeof pair[1] === "string" ? pair[1] : "";
    if (!rel) continue;

    // 1. Full `<bundle>/<rel_path>` inside `/work/`.
    writeMemfsFile(fs, "/work/" + rel, text);

    // 2. Also mount `<rel_path>` without the leading bundle directory when unambiguous.
    const firstSlash = rel.indexOf("/");
    if (firstSlash > 0 && firstSlash + 1 < rel.length) {
      const subRel = rel.slice(firstSlash + 1);
      writeMemfsFile(fs, "/work/" + subRel, text);
    }

    // 3. Also mount flat `<basename>` for `.include model.lib` (first claimant wins).
    const baseSlash = rel.lastIndexOf("/");
    const base = baseSlash >= 0 ? rel.slice(baseSlash + 1) : rel;
    if (base && !claimedBasenames.has(base)) {
      claimedBasenames.add(base);
      writeMemfsFile(fs, "/work/" + base, text);
    }
  }
}

function extractVersionBanner(logText) {
  for (const line of logText.split(/\r?\n/)) {
    const idx = line.indexOf("ngspice-");
    if (idx >= 0) {
      return line
        .slice(idx)
        .replace(/\*+$/, "")
        .trim();
    }
  }
  return "ngspice-wasm";
}

async function runSimulation(msg) {
  const started = performance.now();
  const runId = msg.runId;
  const deck = typeof msg.deck === "string" ? msg.deck : "";
  const lines = [];

  try {
    const factory = await ensureFactory();
    const mod = await factory({
      noInitialRun: true,
      locateFile: (path) => "./" + path,
      print: (line) => {
        if (lines.length < 2000) lines.push(String(line));
      },
      printErr: (line) => {
        if (lines.length < 2000) lines.push(String(line));
      },
    });

    mod.FS.mkdirTree("/work");
    mod.FS.mkdirTree("/usr/local/share/ngspice/scripts");
    const spinitContent =
      typeof msg.spiceinit === "string" && msg.spiceinit.trim().length > 0
        ? msg.spiceinit
        : "* empty batch spinit\n";
    try {
      mod.FS.writeFile("/usr/local/share/ngspice/scripts/spinit", spinitContent);
    } catch (_err) {
      // Ignore if already populated.
    }

    mountModelFiles(mod.FS, msg.modelFiles);
    mod.FS.writeFile("/work/deck.cir", deck);
    mod.FS.chdir("/work");

    let exitCode = 0;
    try {
      const rc = mod.callMain(["-b", "-r", "/work/out.raw", "/work/deck.cir"]);
      if (typeof rc === "number") exitCode = rc;
    } catch (err) {
      if (err && err.name === "ExitStatus" && typeof err.status === "number") {
        exitCode = err.status;
      } else {
        throw err;
      }
    }

    const logText = lines.join("\n");
    const durationMs = Math.max(0, Math.round(performance.now() - started));
    if (exitCode !== 0) {
      self.postMessage({
        runId,
        ok: false,
        error: "ngspice-wasm exited with code " + exitCode + (logText ? ":\n" + logText : ""),
        log: logText,
        durationMs,
      });
      return;
    }

    let rawBytes;
    try {
      rawBytes = mod.FS.readFile("/work/out.raw");
    } catch (err) {
      self.postMessage({
        runId,
        ok: false,
        error:
          "ngspice-wasm did not produce /work/out.raw (" +
          (err && err.message ? err.message : String(err)) +
          ")" +
          (logText ? "\n" + logText : ""),
        log: logText,
        durationMs,
      });
      return;
    }

    if (!rawBytes || rawBytes.byteLength === 0) {
      self.postMessage({
        runId,
        ok: false,
        error: "ngspice-wasm produced an empty .raw output" + (logText ? "\n" + logText : ""),
        log: logText,
        durationMs,
      });
      return;
    }
    if (rawBytes.byteLength > MAX_RAW_BYTES) {
      self.postMessage({
        runId,
        ok: false,
        error: "ngspice-wasm .raw output exceeds 64 MiB limit",
        log: logText,
        durationMs,
      });
      return;
    }

    const transferable = new Uint8Array(rawBytes);
    self.postMessage(
      {
        runId,
        ok: true,
        rawBytes: transferable,
        log: logText,
        durationMs,
        simulatorVersion: extractVersionBanner(logText),
      },
      [transferable.buffer]
    );
  } catch (err) {
    const durationMs = Math.max(0, Math.round(performance.now() - started));
    const logText = lines.join("\n");
    self.postMessage({
      runId,
      ok: false,
      error: err && err.message ? err.message : String(err),
      log: logText,
      durationMs,
    });
  }
}

self.addEventListener("message", (event) => {
  const msg = event.data;
  if (!msg || msg.type !== "run") return;
  void runSimulation(msg);
});
