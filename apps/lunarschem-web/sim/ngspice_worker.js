// SPDX-License-Identifier: GPL-3.0-or-later
// Lazy-loaded browser Web Worker driving isolated batch ngspice-wasm runs inside
// Emscripten MEMFS (with imported WebLibraryHost .lib/.mod files mounted).
//
// XSPICE code models (`./codemodels/*.cm`, WebAssembly side modules) are loaded per run, and
// only the libraries whose models the deck names (`.model x d_dff`), so an analog-only deck
// pays nothing for them. A deck that writes its event-driven nodes with
// `eprvcd ... > digital.vcd` gets that file back as `vcdBytes` next to the `.raw` data.

"use strict";

const MAX_RAW_BYTES = 64 * 1024 * 1024;
const MAX_VCD_BYTES = 64 * 1024 * 1024;
const MAX_CODEMODEL_BYTES = 16 * 1024 * 1024;
const CODEMODEL_DIR = "/usr/local/lib/ngspice";
let cachedFactoryPromise = null;
let codeModelIndexPromise = null;
const codeModelCache = new Map();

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

// The index lists each code-model library and the model types it holds. A build without
// XSPICE has no index; decks then run as before and an XSPICE model fails in ngspice itself.
function loadCodeModelIndex() {
  if (codeModelIndexPromise) {
    return codeModelIndexPromise;
  }
  codeModelIndexPromise = fetch("./codemodels/codemodels.json")
    .then((response) => (response && response.ok ? response.json() : null))
    .then((json) => {
      const libraries = new Map();
      const listed = json && typeof json === "object" ? json.libraries : null;
      if (listed && typeof listed === "object") {
        for (const [name, models] of Object.entries(listed)) {
          if (!/^[a-z0-9_]{1,32}$/.test(name) || !Array.isArray(models)) continue;
          libraries.set(
            name,
            new Set(models.filter((m) => typeof m === "string").map((m) => m.toLowerCase()))
          );
        }
      }
      return libraries;
    })
    .catch(() => new Map());
  return codeModelIndexPromise;
}

// Model types named by `.model <name> <type>` lines, and whether any controlled source uses
// `POLY(...)`, which XSPICE turns into the spice2poly code model.
function scanForCodeModels(texts) {
  const types = new Set();
  let usesPoly = false;
  for (const text of texts) {
    if (typeof text !== "string") continue;
    for (const line of text.split(/\r?\n/)) {
      const model = /^\s*\.model\s+\S+\s+([A-Za-z_][A-Za-z0-9_]*)/i.exec(line);
      if (model) types.add(model[1].toLowerCase());
      if (!usesPoly && /^\s*[efgh]\S*\s.*\bpoly\s*\(/i.test(line)) usesPoly = true;
    }
  }
  return { types, usesPoly };
}

async function neededCodeModels(deck, modelFiles) {
  const index = await loadCodeModelIndex();
  if (index.size === 0) return [];
  const texts = [deck];
  if (Array.isArray(modelFiles)) {
    for (const pair of modelFiles) {
      if (Array.isArray(pair) && typeof pair[1] === "string") texts.push(pair[1]);
    }
  }
  const { types, usesPoly } = scanForCodeModels(texts);
  const needed = [];
  for (const [name, models] of index) {
    if ((name === "spice2poly" && usesPoly) || [...types].some((t) => models.has(t))) {
      needed.push(name);
    }
  }
  return needed;
}

async function fetchCodeModel(name) {
  const cached = codeModelCache.get(name);
  if (cached) return cached;
  const response = await fetch("./codemodels/" + name + ".cm");
  if (!response || !response.ok) {
    throw new Error("code-model library " + name + ".cm is not staged in this build");
  }
  const bytes = new Uint8Array(await response.arrayBuffer());
  if (bytes.byteLength === 0 || bytes.byteLength > MAX_CODEMODEL_BYTES) {
    throw new Error("code-model library " + name + ".cm has an unexpected size");
  }
  codeModelCache.set(name, bytes);
  return bytes;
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
    mod.FS.mkdirTree(CODEMODEL_DIR);
    let codeModelLines = "";
    for (const name of await neededCodeModels(deck, msg.modelFiles)) {
      const path = CODEMODEL_DIR + "/" + name + ".cm";
      mod.FS.writeFile(path, await fetchCodeModel(name));
      codeModelLines += "codemodel " + path + "\n";
    }
    const userSpinit =
      typeof msg.spiceinit === "string" && msg.spiceinit.trim().length > 0
        ? msg.spiceinit
        : "* empty batch spinit\n";
    const spinitContent = codeModelLines + userSpinit;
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
    const transfers = [transferable.buffer];
    const result = {
      runId,
      ok: true,
      rawBytes: transferable,
      log: logText,
      durationMs,
      simulatorVersion: extractVersionBanner(logText),
    };
    let vcdBytes = null;
    try {
      vcdBytes = mod.FS.readFile("/work/digital.vcd");
    } catch (_err) {
      // The deck wrote no digital nodes.
    }
    if (vcdBytes && vcdBytes.byteLength > 0 && vcdBytes.byteLength <= MAX_VCD_BYTES) {
      result.vcdBytes = new Uint8Array(vcdBytes);
      transfers.push(result.vcdBytes.buffer);
    }
    self.postMessage(result, transfers);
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
