# SPDX-License-Identifier: GPL-3.0-or-later
"""Unit and end-to-end tests for the pure-Python `ferroschem` SDK."""

from __future__ import annotations

import json
import os
import shutil
import socketserver
import tempfile
import threading
import unittest
from pathlib import Path
from typing import Any, Dict

import ferroschem
from ferroschem import FerroSchemError


class _MockControlServer(socketserver.ThreadingMixIn, socketserver.TCPServer):
    allow_reuse_address = True

    def __init__(self, expected_token: str) -> None:
        self.expected_token = expected_token
        self.calls: list[tuple[str, Dict[str, Any]]] = []

        class _Handler(socketserver.StreamRequestHandler):
            def handle(handler_self) -> None:
                raw = handler_self.rfile.readline(65536)
                req = json.loads(raw.decode("utf-8"))
                if req.get("token") != self.expected_token:
                    resp = {
                        "jsonrpc": "2.0",
                        "id": req.get("id"),
                        "error": {"code": -32001, "message": "unauthorized"},
                    }
                elif req.get("method") == "ping":
                    resp = {"jsonrpc": "2.0", "id": req.get("id"), "result": {"ok": True}}
                elif req.get("method") == "execute":
                    params = req["params"]
                    self.calls.append((params["id"], params.get("params", {})))
                    resp = {
                        "jsonrpc": "2.0",
                        "id": req.get("id"),
                        "result": {"echo": params["id"]},
                    }
                else:
                    resp = {
                        "jsonrpc": "2.0",
                        "id": req.get("id"),
                        "error": {"code": -32601, "message": "unknown"},
                    }
                handler_self.wfile.write((json.dumps(resp) + "\n").encode("utf-8"))
                handler_self.wfile.flush()

        super().__init__(("127.0.0.1", 0), _Handler)


class PythonSdkTests(unittest.TestCase):
    def test_connect_over_loopback_discovery_file_and_auth_checks(self) -> None:
        server = _MockControlServer("secret-token-123")
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            host, port = server.server_address
            with tempfile.TemporaryDirectory() as tmp:
                disc = Path(tmp) / "session.json"
                disc.write_text(
                    json.dumps({"addr": f"{host}:{port}", "token": "secret-token-123"}),
                    encoding="utf-8",
                )
                with ferroschem.connect(session_file=disc) as client:
                    self.assertEqual(client.ping()["ok"], True)
                    res = client.execute("sch.wire.count", {})
                    self.assertEqual(res["echo"], "sch.wire.count")

                with self.assertRaises(FerroSchemError):
                    bad = ferroschem.connect(addr=f"{host}:{port}", token="wrong-token")
                    bad.ping()

                with self.assertRaises(FerroSchemError):
                    ferroschem.connect(addr="192.0.2.10:1234", token="tok")
        finally:
            server.shutdown()
            server.server_close()
            thread.join(timeout=2.0)

    def test_headless_atomic_divider_lua_render_undo_and_optional_ngspice(self) -> None:
        with ferroschem.headless(name="py_divider.fsch") as s:
            self.assertEqual(s.ping()["ok"], True)

            with s.atomic("Build divider") as b:
                b.place("fundamentals/vsource.fsym", (0, 60), props={"name": "V1", "value": "5"})
                b.place("fundamentals/res.fsym", (100, 0), props={"name": "R1", "value": "1k"})
                b.place("fundamentals/res.fsym", (100, 120), props={"name": "R2", "value": "1k"})
                b.add_wire((0, 0), (100, 0), lab="VIN")
                b.add_wire((100, 60), (140, 60), lab="VOUT")
                b.add_wire((0, 120), (100, 120), lab="0")
                b.add_wire((0, 0), (0, 30))
                b.add_wire((0, 90), (0, 120))
                b.add_wire((100, -30), (100, 0))
                b.add_wire((100, 30), (100, 90))
                b.add_wire((100, 150), (100, 120))

            # Wait: check fundamental res pin coords cleanly via a direct Lua/netlist check!
            # V1, R1, R2 plus one net label part per `lab` (VIN, VOUT, 0).
            insts = s.instances()
            self.assertEqual(len(insts), 6)

            lua_out = s.eval_lua(
                'print("from_py"); return { n = #ferroschem.list_instances() }'
            )
            self.assertEqual(lua_out["stdout"], ["from_py"])
            self.assertEqual(lua_out["result"]["n"], 6)

            svg = s.render("svg")["svg"]
            self.assertIn("<svg", svg)
            png = s.render_png_bytes(width=128, height=96)
            self.assertTrue(png.startswith(b"\x89PNG\r\n\x1a\n"))

            spice = s.netlist_spice()["spice"]
            self.assertIn("V1", spice)
            self.assertIn("R1", spice)
            self.assertIn("R2", spice)

            # One atomic batch undoes in one step.
            expected_wires = s.wire_count()
            self.assertGreaterEqual(expected_wires, 8)
            s.undo()
            self.assertEqual(s.wire_count(), 0)
            s.redo()
            self.assertEqual(s.wire_count(), expected_wires)

            if shutil.which("ngspice") is not None:
                s.load_text(
                    "(ferroschem_sch (version 1))\n",
                    name="sim_div.fsch",
                )
                with s.atomic("Clean grounded divider") as b2:
                    b2.place("fundamentals/vsource.fsym", (0, 0), props={"name": "V1", "value": "5"})
                    b2.place("fundamentals/res.fsym", (100, 0), props={"name": "R1", "value": "1k"})
                    b2.place("fundamentals/res.fsym", (100, 60), props={"name": "R2", "value": "1k"})
                    b2.add_wire((0, -30), (100, -30), lab="VIN")
                    b2.add_wire((100, 30), (160, 30), lab="VOUT")
                    b2.add_wire((100, 90), (0, 90), lab="0")
                    b2.add_wire((0, 90), (0, 30), lab="0")
                s.configure_sim(mode="op")
                sim_out = s.run_sim()
                self.assertIn("plots", sim_out)
                op = s.sim_op_summary()
                nodes = {n["name"].lower(): n["value"] for n in op.get("node_voltages", [])}
                self.assertIn("v(vout)", nodes)
                self.assertAlmostEqual(nodes["v(vout)"], 2.5, places=2)

                s.configure_sim(mode="tran", tran={"step": "10n", "stop": "100n"})
                s.run_sim()
                wf = s.waveform(["v(vout)"])
                self.assertEqual(len(wf.ys), 1)
                self.assertGreater(len(wf.x), 1)
                self.assertAlmostEqual(wf.ys["v(vout)"][-1], 2.5, places=2)

    def test_transport_and_session_validation_guards(self) -> None:
        from ferroschem.transport import (
            MAX_DISCOVERY_BYTES,
            _read_bounded_discovery,
            _unwrap_rpc_response,
        )

        with tempfile.TemporaryDirectory() as tmp:
            oversized = Path(tmp) / "big_session.json"
            oversized.write_bytes(b"{" + b"x" * (MAX_DISCOVERY_BYTES + 16) + b"}")
            with self.assertRaises(FerroSchemError):
                _read_bounded_discovery(oversized)

        with self.assertRaises(FerroSchemError):
            _unwrap_rpc_response(
                json.dumps({"jsonrpc": "2.0", "id": 99, "result": {}}),
                expected_id=1,
            )

        with ferroschem.headless(name="bool_guard.fsch") as s:
            with self.assertRaises(TypeError):
                s.set_prop(True, "value", "1k")
            with self.assertRaises(TypeError):
                s.place("fundamentals/res.fsym", (0, 0), bogus_opt=123)
            with s.atomic("Named placement and target resolution") as b:
                b.place("fundamentals/res.fsym", (0, 0), name="QR1")
                b.set_prop("QR1", "value", "3.3k")
                b.set_prop({"kind": "instance", "name": "QR1"}, "m", "2")
            insts = s.instances()
            self.assertEqual(insts[0]["name"], "QR1")
            spice = s.netlist_spice()["spice"]
            self.assertIn("QR1 ", spice)
            self.assertIn("3.3k", spice)
            self.assertIn("m=2", spice)
            with self.assertRaises(KeyError):
                s.set_prop("DOES_NOT_EXIST", "value", "1k")


if __name__ == "__main__":
    unittest.main()
