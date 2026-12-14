// SPDX-License-Identifier: GPL-3.0-or-later
// Lists the symbols that ngspice's code-model side modules (`*.cm`) import, as an
// Emscripten EXPORTED_FUNCTIONS JSON list, so the main module can be linked with
// `-sMAIN_MODULE=2` (export only what the side modules use) instead of exporting everything.
//
// usage: node ngspice-wasm-exports.cjs <file.cm>... > exports.json

"use strict";

const fs = require("node:fs");

// Provided by the dynamic linker itself, not by the main module's code.
const LINKER_PROVIDED = new Set([
  "memory",
  "__memory_base",
  "__table_base",
  "__stack_pointer",
  "__indirect_function_table",
]);

const names = new Set(["_main"]);
for (const path of process.argv.slice(2)) {
  const module = new WebAssembly.Module(fs.readFileSync(path));
  // A symbol the side module defines itself can still appear in GOT.* when its address is
  // taken; only what it does not define must come from the main module.
  const own = new Set(WebAssembly.Module.exports(module).map((entry) => entry.name));
  for (const entry of WebAssembly.Module.imports(module)) {
    if (!["env", "GOT.mem", "GOT.func"].includes(entry.module)) continue;
    if (LINKER_PROVIDED.has(entry.name) || own.has(entry.name)) continue;
    names.add("_" + entry.name);
  }
}
process.stdout.write(JSON.stringify([...names].sort()) + "\n");
