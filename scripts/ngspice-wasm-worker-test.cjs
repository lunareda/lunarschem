// SPDX-License-Identifier: GPL-3.0-or-later
// Runs the browser worker (`apps/ferroschem-web/sim/ngspice_worker.js`) under Node against a
// built ngspice-wasm with XSPICE code models, as `cargo xtask ngspice-wasm` does after a
// build. Checks that a mixed-signal deck loads only the digital code models, returns its
// `.raw` data and the event-driven nodes as VCD, and ends without a fault; and that an
// analog-only deck loads no code models at all.
//
// usage: node ngspice-wasm-worker-test.cjs <ngspice build dir> <ngspice_worker.js>

"use strict";

const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const [buildDir, workerPath] = process.argv.slice(2).map((p) => path.resolve(p));
if (!buildDir || !workerPath) {
  console.error("usage: node ngspice-wasm-worker-test.cjs <build dir> <worker.js>");
  process.exit(2);
}

// Emscripten's loader opens `./ngspice.wasm` from the current folder under Node.
process.chdir(buildDir);

const fetched = [];
const replies = [];
let onMessage = null;

// The worker resolves everything relative to its own folder (`./ngspice.js`,
// `./codemodels/...`); here that folder is the build output.
function local(url) {
  return path.join(buildDir, String(url).replace(/^\.\//, ""));
}

const sandbox = {
  console,
  performance,
  Promise,
  Uint8Array,
  Map,
  Set,
  Error,
  JSON,
  Object,
  Array,
  String,
  Math,
  WebAssembly,
  require,
  self: {
    addEventListener: (type, fn) => {
      if (type === "message") onMessage = fn;
    },
    postMessage: (msg) => replies.push(msg),
  },
  fetch: async (url) => {
    fetched.push(String(url));
    const file = local(url);
    if (!fs.existsSync(file)) return { ok: false };
    const bytes = fs.readFileSync(file);
    return {
      ok: true,
      json: async () => JSON.parse(bytes.toString("utf8")),
      arrayBuffer: async () => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length),
    };
  },
  importScripts: (url) => {
    // Emscripten's MODULARIZE output exports the factory under CommonJS.
    sandbox.createNgspice = require(local(url));
  },
};
sandbox.globalThis = sandbox;
vm.createContext(sandbox);
vm.runInContext(fs.readFileSync(workerPath, "utf8"), sandbox, { filename: workerPath });

function run(runId, deck) {
  const before = replies.length;
  onMessage({ data: { type: "run", runId, deck, modelFiles: [], spiceinit: "" } });
  return new Promise((resolve, reject) => {
    const started = Date.now();
    const poll = () => {
      if (replies.length > before) return resolve(replies[replies.length - 1]);
      if (Date.now() - started > 60000) return reject(new Error("worker gave no answer"));
      setTimeout(poll, 20);
    };
    poll();
  });
}

function check(condition, message, reply) {
  if (!condition) {
    throw new Error(message + (reply && reply.log ? "\n" + reply.log : ""));
  }
}

const MIXED = [
  "* sine -> adc_bridge -> divide-by-two flip-flop -> dac_bridge",
  "V1 in 0 SIN(0.9 0.9 10MEG)",
  "A1 [in] [din] adc1",
  ".model adc1 adc_bridge(in_low=0.9 in_high=0.9)",
  "A2 din dclk_n inv1",
  ".model inv1 d_inverter",
  "A3 q_n din null null q q_n dff1",
  ".model dff1 d_dff",
  "A4 [q] [qa] dac1",
  ".model dac1 dac_bridge(out_low=0 out_high=1.8 t_rise=1n t_fall=1n)",
  "R1 qa 0 1k",
  ".tran 1n 400n",
  ".control",
  "run",
  "eprvcd din q > digital.vcd",
  ".endc",
  ".end",
  "",
].join("\n");

const ANALOG = ["* RC", "V1 in 0 PULSE(0 1 0 1n 1n 50n 100n)", "R1 in out 1k", "C1 out 0 10p", ".tran 1n 200n", ".end", ""].join("\n");

(async () => {
  const mixed = await run(1, MIXED);
  check(mixed.ok, "mixed-signal run failed: " + mixed.error, mixed);
  const head = Buffer.from(mixed.rawBytes.slice(0, 512)).toString("utf8");
  check(head.includes("Variables:") && head.includes("v(qa)"), "unexpected .raw header:\n" + head, mixed);
  check(mixed.vcdBytes && mixed.vcdBytes.byteLength > 0, "no digital.vcd came back", mixed);
  const vcd = Buffer.from(mixed.vcdBytes).toString("utf8");
  check(/\$var wire 1 \S+ q \$end/.test(vcd), "VCD does not declare q:\n" + vcd, mixed);
  // The flip-flop halves the 10 MHz clock: q changes about every 100 ns in 400 ns.
  const qId = /\$var wire 1 (\S+) q \$end/.exec(vcd)[1];
  const qChanges = vcd.split("\n").filter((l) => l === "0" + qId || l === "1" + qId).length;
  check(qChanges >= 4, "q changed " + qChanges + " times, expected at least 4:\n" + vcd, mixed);
  const mixedFetches = fetched.filter((u) => u.endsWith(".cm"));
  check(
    mixedFetches.length === 1 && mixedFetches[0].endsWith("/digital.cm"),
    "expected only digital.cm to load, got " + JSON.stringify(mixedFetches),
    mixed
  );

  fetched.length = 0;
  const analog = await run(2, ANALOG);
  check(analog.ok, "analog run failed: " + analog.error, analog);
  check(!analog.vcdBytes, "an analog-only run returned VCD data", analog);
  check(fetched.every((u) => !u.endsWith(".cm")), "analog-only run loaded code models", analog);

  console.log(
    "ngspice-wasm worker test OK: mixed-signal run gave " +
      mixed.rawBytes.byteLength +
      " raw bytes and " +
      mixed.vcdBytes.byteLength +
      " VCD bytes (q changed " +
      qChanges +
      " times); analog run loaded no code models"
  );
})().catch((err) => {
  console.error(err && err.stack ? err.stack : String(err));
  process.exit(1);
});
