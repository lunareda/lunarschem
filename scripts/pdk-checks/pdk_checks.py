#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Runs LunarSchem's netlist, simulation, DRC, LVS and extraction on real designs and the PDKs' own
examples, the way a user runs them, and says which results are as expected.

Two suites:
  smoke  one small Sky130 block through netlist, simulation, DRC and LVS (every push)
  full   the three PDKs: every PDK example netlisted, real blocks through DRC, LVS, extraction and
         simulation, and a planted fault in each kind of check (nightly and before merges into main)

The tools and PDKs come from .github/actions/pdk-setup. The designs are open-source repositories at
fixed commits, fetched into --work; none of their scripts or start-up files is run. A case marked
`known` is a failure we already know about: it is reported but does not fail the run.

Needs: LUNARSCHEM_CLI (the release command line), PDK_ROOT, magic, netgen, klayout and ngspice.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time
from dataclasses import dataclass, field
from pathlib import Path

from cells import cut, gds_index

# Designs, at the commits the M11 stress test used.
REPOS = {
    "ttsky26c": ("algofoogle/ttsky26c-analog-stuff", "7c57a0f4e9ef30931fac00a5a04a27e5276776f0"),
    "ttihp26b": ("algofoogle/ttihp26b-analog-junk", "8f442d6ad20650b505ab2177b421bbff33da6d1f"),
    "bandgap": (
        "jonahsaunders/gf180mcu_jonah_saunders_ip__bandgap",
        "1ca83aab8f73ae0d661eb730c394a03c368d213c",
    ),
}

# Per PDK: its folder name, the layer of the first metal (GDS layer/datatype) for a planted DRC
# fault, and the Magic layer name for the same.
PDKS = {
    "sky130A": {"metal1": (68, 20), "magic_metal1": "metal1"},
    "gf180mcuD": {"metal1": (34, 0), "magic_metal1": "metal1"},
    "ihp-sg13g2": {"metal1": (8, 0), "magic_metal1": "metal1"},
}


@dataclass
class Case:
    name: str
    kind: str  # netlist-gate, sim, drc, lvs, pex
    pdk: str
    args: dict = field(default_factory=dict)
    known: str = ""  # why a failure here is already known
    timeout: int = 900


@dataclass
class Result:
    case: Case
    ok: bool
    detail: str
    seconds: float


def design(repo: str, path: str) -> str:
    return f"@{repo}/{path}"


SKY = "ttsky26c"
IHP = "ttihp26b"


def smoke_cases() -> list:
    return [
        Case("Sky130 icell: netlist", "netlist", "sky130A",
             {"sch": design(SKY, "xschem/icell.sch"), "lib": design(SKY, "xschem")}),
        Case("Sky130 icell testbench: simulation", "sim", "sky130A",
             {"sch": design(SKY, "xschem/tb_icell.sch"), "lib": design(SKY, "xschem")}),
        Case("Sky130 icell: DRC with Magic, and a planted fault", "drc", "sky130A",
             {"layout": design(SKY, "magic/icell.mag"), "tool": "magic"}),
        Case("Sky130 icell: LVS with Magic and Netgen, and a planted fault", "lvs", "sky130A",
             {"layout": design(SKY, "magic/icell.mag"), "sch": design(SKY, "xschem/icell.sch"),
              "lib": design(SKY, "xschem"), "tool": "netgen", "plant": "missing"}),
    ]


def full_cases() -> list:
    cases = []
    for pdk in ("sky130A", "gf180mcuD", "ihp-sg13g2"):
        cases.append(Case(f"{pdk}: every example schematic netlists", "netlist-gate", pdk,
                          timeout=3600))

    # LVS with Magic and Netgen on the real blocks of the stress test.
    for block in ("icell", "roinv", "ringosc", "vbias050", "thermo15", "csdac255", "array255x"):
        cases.append(Case(f"Sky130 {block}: LVS with Magic and Netgen", "lvs", "sky130A",
                          {"layout": design(SKY, f"magic/{block}.mag"),
                           "sch": design(SKY, f"xschem/{block}.sch"),
                           "lib": design(SKY, "xschem"), "tool": "netgen",
                           "plant": "missing" if block == "icell" else ""}))
    cases.append(Case("Sky130 row15x: LVS with Magic and Netgen (a mismatch in the design)", "lvs",
                      "sky130A",
                      {"layout": design(SKY, "magic/row15x.mag"),
                       "sch": design(SKY, "xschem/row15x.sch"), "lib": design(SKY, "xschem"),
                       "tool": "netgen", "expect": "mismatch"}))
    for block in ("inverter", "comparator", "r2r_dac", "vbias"):
        cases.append(Case(f"IHP {block}: LVS with Magic and Netgen", "lvs", "ihp-sg13g2",
                          {"layout": design(IHP, f"magic/{block}.mag"),
                           "sch": design(IHP, f"xschem/{block}.sch"),
                           "lib": design(IHP, "xschem"), "tool": "netgen",
                           "plant": "missing" if block == "inverter" else ""}))

    # LVS with the PDKs' own KLayout decks.
    cases.append(Case("GF180 bandgap: LVS with the PDK's KLayout deck, and a planted fault", "lvs",
                      "gf180mcuD",
                      {"layout": design("bandgap", "layout/release/Bandgap_Core_Res.gds"),
                       "sch": design("bandgap", "Bandgap_Core_Res.sch"),
                       "lib": design("bandgap", "."), "tool": "klayout", "plant": "size"},
                      timeout=1800))
    cases.append(Case("Sky130 icell: LVS with the PDK's KLayout deck", "lvs", "sky130A",
                      {"layout": design(SKY, "gds/tt_um_algofoogle_ttsky26c_analog.gds"),
                       "cell": "icell", "sch": design(SKY, "xschem/icell.sch"),
                       "lib": design(SKY, "xschem"), "tool": "klayout"}))
    cases.append(Case("IHP comparator: LVS with the PDK's KLayout deck", "lvs", "ihp-sg13g2",
                      {"layout": design(IHP, "gds/tt_um_algofoogle_analog_junk.gds"),
                       "cell": "comparator", "sch": design(IHP, "xschem/comparator.sch"),
                       "lib": design(IHP, "xschem"), "tool": "klayout"}))

    # DRC, one real cell of each PDK with both tools, each with a planted fault.
    cases.append(Case("Sky130 icell: DRC with Magic", "drc", "sky130A",
                      {"layout": design(SKY, "magic/icell.mag"), "tool": "magic"}))
    cases.append(Case("IHP inverter: DRC with Magic", "drc", "ihp-sg13g2",
                      {"layout": design(IHP, "magic/inverter.mag"), "tool": "magic"}))
    cases.append(Case("Sky130 icell: DRC with the PDK's KLayout deck", "drc", "sky130A",
                      {"layout": design(SKY, "gds/tt_um_algofoogle_ttsky26c_analog.gds"),
                       "cell": "icell", "tool": "klayout"}))
    cases.append(Case("IHP comparator: DRC with the PDK's KLayout deck", "drc", "ihp-sg13g2",
                      {"layout": design(IHP, "gds/tt_um_algofoogle_analog_junk.gds"),
                       "cell": "comparator", "tool": "klayout"}))
    for tool in ("magic", "klayout"):
        cases.append(Case(f"GF180 bandgap: DRC with {'Magic' if tool == 'magic' else 'the PDK KLayout deck'}",
                          "drc", "gf180mcuD",
                          {"layout": design("bandgap", "layout/release/Bandgap_Core_Res.gds"),
                           "tool": tool}, timeout=1800))

    # Parasitic extraction.
    cases.append(Case("Sky130 ringosc: extraction", "pex", "sky130A",
                      {"layout": design(SKY, "magic/ringosc.mag")}))
    cases.append(Case("IHP comparator: extraction", "pex", "ihp-sg13g2",
                      {"layout": design(IHP, "magic/comparator.mag")}))

    # Contacts in cells of their own, in a cell of few shapes: clean by the PDK's own script.
    cases.append(Case("Sky130 SRAM inverter: DRC with Magic reports nothing for its contact cells", "drc",
                      "sky130A", {"layout": "pdk:sky130A/libs.ref/sky130_sram_macros/gds/sky130_sram_1kbyte_1rw1r_8x1024_8.gds",
                                  "cell": "sky130_sram_1kbyte_1rw1r_8x1024_8_pinv_17", "tool": "magic",
                                  "clean": True}))

    # From GDSII, a high-voltage transistor's contacts are in cells of their own: read apart, it is lost.
    cases.append(Case("Sky130 high-voltage transistors from GDSII: extraction keeps them", "pex", "sky130A",
                      {"layout": "cut:sky130A/libs.ref/sky130_fd_io:sky130_fd_pr__nfet_01v8__example_55959141808252",
                       "cell": "sky130_fd_pr__nfet_01v8__example_55959141808252", "devices": 2}))

    # The same from GDSII in LVS: a sub-cell left below the top can lose its substrate connection.
    clamp = "sky130_fd_io__top_hvclampv2"
    cases.append(Case("Sky130 high-voltage clamp from GDSII: LVS matches the library netlist", "lvs", "sky130A",
                      {"layout": f"cut:sky130A/libs.ref/sky130_fd_io:{clamp}", "cell": clamp,
                       "sch": "pdk:sky130A/libs.ref/sky130_fd_io/spice/sky130_fd_io.spice", "sch_cell": clamp,
                       "tool": "netgen"}))

    # A metal capacitor is known to Magic by its cell only: extraction must keep it (two transistors and it).
    cases.append(Case("Sky130 metal capacitor beside an inverter: extraction keeps it", "pex", "sky130A",
                      {"layout": str(Path(__file__).resolve().parent / "designs/vpp_cap.mag"), "devices": 3}))

    # Simulation of the designs' own testbenches.
    for tb in ("tb_icell", "tb_vbias", "tb_thermo15"):
        cases.append(Case(f"Sky130 {tb}: simulation", "sim", "sky130A",
                          {"sch": design(SKY, f"xschem/{tb}.sch"), "lib": design(SKY, "xschem")}))
    for tb in ("tb_inverter", "tb_comparator", "tb_r2r_dac"):
        cases.append(Case(f"IHP {tb}: simulation", "sim", "ihp-sg13g2",
                          {"sch": design(IHP, f"xschem/{tb}.sch"), "lib": design(IHP, "xschem")}))
    return cases


class Runner:
    def __init__(self, cli: str, pdk_root: Path, work: Path, out: Path):
        self.cli = cli
        self.pdk_root = pdk_root
        self.work = work
        self.out = out
        self.count = 0
        self.logs = []

    # --- inputs ---------------------------------------------------------------------------------

    def path(self, value: str) -> Path:
        """`@repo/path` is a file of a fetched design, `pdk:path` one of the PDKs, `cut:library:cell`
        a cell of a PDK library cut out of its GDSII."""
        if value.startswith("cut:"):
            _, library, cell = value.split(":")
            target = self.out / "cut" / f"{cell}.gds"
            if not target.exists():
                cut(gds_index(str(self.pdk_root / library)), cell, target)
            return target
        if value.startswith("pdk:"):
            return self.pdk_root / value[4:]
        if not value.startswith("@"):
            return Path(value)
        repo, _, rest = value[1:].partition("/")
        return self.work / "designs" / repo / rest

    def fetch(self, repos) -> None:
        for key in repos:
            name, commit = REPOS[key]
            target = self.work / "designs" / key
            if (target / ".git").exists() and self.git(target, "rev-parse", "HEAD") == commit:
                continue
            shutil.rmtree(target, ignore_errors=True)
            target.mkdir(parents=True)
            self.git(target, "init", "-q")
            self.git(target, "fetch", "-q", "--depth", "1", f"https://github.com/{name}", commit)
            self.git(target, "checkout", "-q", "FETCH_HEAD")

    @staticmethod
    def git(cwd: Path, *args: str) -> str:
        env = dict(os.environ, GIT_LFS_SKIP_SMUDGE="1", GIT_TERMINAL_PROMPT="0")
        done = subprocess.run(["git", *args], cwd=cwd, env=env, capture_output=True, text=True)
        if done.returncode != 0 and args[0] != "rev-parse":
            raise RuntimeError(f"git {' '.join(args)}: {done.stderr.strip()}")
        return done.stdout.strip()

    def rcfile(self, pdk: str) -> str:
        return str(self.pdk_root / pdk / "libs.tech" / "xschem" / "xschemrc")

    # --- running --------------------------------------------------------------------------------

    def run(self, case: Case, args: list, timeout=None, label="", cwd=None) -> tuple:
        """Run the command line; return (exit code, stdout, stderr), keeping a log."""
        self.count += 1
        env = dict(os.environ, PDK=case.pdk, PDK_ROOT=str(self.pdk_root))
        try:
            done = subprocess.run([self.cli, *args], env=env, capture_output=True, text=True,
                                  timeout=timeout or case.timeout, cwd=cwd)
            code, out, err = done.returncode, done.stdout, done.stderr
        except subprocess.TimeoutExpired as e:
            code = None
            out = e.stdout.decode() if isinstance(e.stdout, bytes) else (e.stdout or "")
            err = f"timed out after {timeout or case.timeout} s"
        log = self.out / "logs" / f"{self.count:03d}-{slug(case.name)}{label}.log"
        log.parent.mkdir(parents=True, exist_ok=True)
        log.write_text(f"$ {' '.join(args)}\nexit {code}\n--- stdout\n{out}\n--- stderr\n{err}\n")
        self.logs.append(log)
        return code, out, err

    def check(self, case: Case) -> Result:
        start = time.time()
        self.logs = []
        try:
            ok, detail = getattr(self, "check_" + case.kind.replace("-", "_"))(case)
        except Exception as e:  # a broken harness or input is a failure of the case, not a crash
            ok, detail = False, f"harness error: {e}"
        if not ok:
            # The artifact keeps every log; the end of the failing ones goes in the job log too.
            for log in self.logs[-2:]:
                lines = log.read_text(errors="replace").splitlines()
                print(f"--- {log.name} (last 30 lines)")
                print("\n".join(line[:300] for line in lines[-30:]))
        return Result(case, ok, detail, time.time() - start)

    def netlist_args(self, case: Case) -> list:
        a = case.args
        if "sch_cell" in a:  # A SPICE netlist: no symbols to find.
            return ["--schematic-cell", a["sch_cell"]]
        return ["--rcfile", self.rcfile(case.pdk), "--lib", str(self.path(a["lib"]))]

    def check_netlist(self, case: Case) -> tuple:
        sch = self.path(case.args["sch"])
        code, out, err = self.run(case, ["netlist", str(sch), *self.netlist_args(case), "--strict"])
        lines = sum(1 for line in out.splitlines() if line[:1] in "XMRCQDLV")
        if code != 0:
            return False, f"exit {code}: {last_line(err)}"
        return lines > 0, f"{lines} device lines"

    def check_netlist_gate(self, case: Case) -> tuple:
        root = self.pdk_root / case.pdk / "libs.tech" / "xschem"
        files = sorted(p for p in root.rglob("*.sch") if p.is_file())
        failed, strict_failed = [], []
        for sch in files:
            code, _, err = self.run(case, ["netlist", str(sch), "--rcfile", self.rcfile(case.pdk),
                                           "-o", os.devnull], timeout=120, label="-default")
            if code != 0:
                failed.append(f"{sch.relative_to(root)} ({last_line(err)})")
                continue
            code, _, _ = self.run(case, ["netlist", str(sch), "--rcfile", self.rcfile(case.pdk),
                                         "--strict", "-o", os.devnull], timeout=120,
                                  label="-strict")
            if code != 0:
                strict_failed.append(str(sch.relative_to(root)))
        detail = (f"{len(files) - len(failed)} of {len(files)} netlist; "
                  f"{len(files) - len(failed) - len(strict_failed)} also with --strict")
        if strict_failed:
            detail += f" (not strict: {', '.join(strict_failed[:5])})"
        if failed:
            detail += f"; failed: {'; '.join(failed[:5])}"
        return bool(files) and not failed, detail

    def check_sim(self, case: Case) -> tuple:
        """Simulate the testbench, then measure what it saves: every value must be a finite number,
        and a signal named in `expect` must stay within its range."""
        sch = self.path(case.args["sch"])
        base = ["sim", str(sch), *self.netlist_args(case), "--timeout", "280", "--json"]
        # Testbenches name included files relative to the folder they are opened from.
        code, out, err = self.run(case, base, cwd=sch.parent)
        if code != 0:
            return False, f"exit {code}: {last_line(err)}"
        report = json.loads(out)
        exit_code = (report.get("run") or {}).get("exit_code")
        if exit_code not in (0, None):
            return False, f"ngspice exit {exit_code}"
        names = [n for n in signal_names(report.get("signals"))
                 if n.lower() not in ("time", "frequency", "v-sweep", "temp-sweep")]
        if not names:
            return False, "no signals"
        wanted = list(case.args.get("expect", {}))
        voltages_first = sorted(names, key=lambda n: not n.lower().startswith("v("))
        picked = [n for n in names if any(w in n.lower() for w in wanted)] or voltages_first
        measure = []
        for name in picked[:6]:
            measure += ["--measure", name]
        code, out, err = self.run(case, base + measure, label="-measure", cwd=sch.parent)
        if code != 0:
            return False, f"measuring: exit {code}: {last_line(err)}"
        parts, ok = [], True
        for m in json.loads(out).get("measurements") or []:
            stats = m.get("stats") or {}
            lo, hi = stats.get("min"), stats.get("max")
            if not all(isinstance(v, (int, float)) and v == v and abs(v) < 1e30
                       for v in (lo, hi)):
                ok = False
                parts.append(f"{m.get('signal')}: no finite values")
                continue
            parts.append(f"{m.get('signal')} {lo:.4g} to {hi:.4g}")
            for key, (want_lo, want_hi) in case.args.get("expect", {}).items():
                if key in str(m.get("signal", "")).lower() and not (
                        want_lo <= lo and hi <= want_hi):
                    ok = False
                    parts[-1] += f" (expected within {want_lo} to {want_hi})"
        return ok, f"{len(names)} signals; " + "; ".join(parts)

    def drc(self, case: Case, layout: Path, label="") -> tuple:
        args = ["drc", str(layout), "--tool", case.args["tool"], "--pdk", case.pdk, "--json",
                "--max-markers", "100000"]
        if "cell" in case.args:
            args += ["--cell", case.args["cell"]]
        code, out, err = self.run(case, args, label=label)
        if code not in (0, 2):
            return None, f"did not finish: {last_line(err)}"
        report = json.loads(out)
        return int(report.get("violations") or 0), report.get("status", "")

    def check_drc(self, case: Case) -> tuple:
        layout = self.path(case.args["layout"])
        good, status = self.drc(case, layout)
        if good is None:
            return False, status
        if case.args.get("clean"):
            return good == 0, f"{good} violations ({status})" + ("" if good == 0 else " (expected none)")
        broken = self.plant_drc_fault(case, layout)
        bad, _ = self.drc(case, broken, label="-planted")
        if bad is None:
            return False, "the planted copy did not finish"
        found = bad > good
        return found, (f"{good} violations ({status}); with a sub-minimum metal 1 shape "
                       f"{bad}" + ("" if found else ": NOT FOUND"))

    def lvs(self, case: Case, sch: Path, label="") -> tuple:
        a = case.args
        args = ["lvs", str(self.path(a["layout"])), str(sch), "--tool", a["tool"], "--pdk",
                case.pdk, *self.netlist_args(case), "--json"]
        if "cell" in a:
            args += ["--cell", a["cell"]]
        code, out, err = self.run(case, args, label=label)
        if code not in (0, 2):
            return None, f"did not finish: {last_line(err)}"
        report = json.loads(out)
        devices = report.get("devices") or {}
        return report.get("status"), (f"{report.get('status')}, devices layout "
                                      f"{devices.get('layout')} schematic "
                                      f"{devices.get('schematic')}")

    def check_lvs(self, case: Case) -> tuple:
        sch = self.path(case.args["sch"])
        expect = case.args.get("expect", "match")
        status, detail = self.lvs(case, sch)
        ok = status == expect
        if ok and case.args.get("plant"):
            broken, fault = plant_lvs_fault(sch, case.args["plant"])
            bad, bad_detail = self.lvs(case, broken, label="-planted")
            caught = bad == "mismatch"
            ok = caught
            detail += f"; {fault}: {bad_detail}" + ("" if caught else " NOT CAUGHT")
        return ok, detail

    def check_pex(self, case: Case) -> tuple:
        layout = self.path(case.args["layout"])
        target = self.out / "pex" / (layout.stem + ".spice")
        target.parent.mkdir(parents=True, exist_ok=True)
        code, out, err = self.run(case, ["pex", str(layout), "--pdk", case.pdk, "-o", str(target)])
        if code != 0:
            return False, f"exit {code}: {last_line(err)}"
        text = target.read_text(errors="replace") if target.exists() else ""
        devices = sum(1 for line in text.splitlines() if line[:1] in "XMxm")
        caps = sum(1 for line in text.splitlines() if line[:1] in "Cc")
        wanted = case.args.get("devices")
        if not wanted:
            return devices > 0, f"{devices} devices, {caps} capacitors"
        # The command line's own count: the written file also holds the lines around the circuit.
        told = re.search(r"(\d+) devices", out)
        found = int(told.group(1)) if told else 0
        return found == wanted, f"{found} devices" + ("" if found == wanted else f" (expected {wanted})")

    # --- planted faults -------------------------------------------------------------------------

    def plant_drc_fault(self, case: Case, layout: Path) -> Path:
        """A copy of the layout with a metal 1 square far below the minimum width."""
        target = self.out / "planted" / slug(case.name) / layout.name
        target.parent.mkdir(parents=True, exist_ok=True)
        if layout.suffix == ".mag":
            # Magic finds the cell's subcells beside it, so the copy goes beside the original.
            target = layout.with_name(layout.stem + "_planted.mag")
            text = layout.read_text()
            layer = PDKS[case.pdk]["magic_metal1"]
            shape = f"<< {layer} >>\nrect -1000 -1000 -999 -999\n"
            at = re.search(r"^(<< labels >>|use |<< properties >>|<< end >>)", text, re.M)
            pos = at.start() if at else len(text)
            target.write_text(text[:pos] + shape + text[pos:])
            return target
        layer, datatype = PDKS[case.pdk]["metal1"]
        script = self.out / "planted" / "plant.py"
        script.write_text(
            "import pya\n"
            "layout = pya.Layout()\n"
            "layout.read(src)\n"
            "top = layout.cell(cell) if cell else layout.top_cell()\n"
            "li = layout.layer(int(lnum), int(dtype))\n"
            "um = 1.0 / layout.dbu\n"
            "box = top.bbox()\n"
            "top.shapes(li).insert(pya.Box(box.left - int(5 * um), box.bottom - int(5 * um),\n"
            "                              box.left - int(5 * um) + int(0.02 * um),\n"
            "                              box.bottom - int(5 * um) + int(0.02 * um)))\n"
            "layout.write(dst)\n")
        subprocess.run(["klayout", "-b", "-r", str(script), "-rd", f"src={layout}",
                        "-rd", f"dst={target}", "-rd", f"lnum={layer}", "-rd",
                        f"dtype={datatype}", "-rd", f"cell={case.args.get('cell', '')}"],
                       check=True, capture_output=True, timeout=600)
        return target


def signal_names(value) -> list:
    """The names of the signals in the command line's signal list, whatever its nesting."""
    found = []
    if isinstance(value, dict):
        if isinstance(value.get("name"), str) and ("kind" in value or "unit" in value):
            found.append(value["name"])
        for v in value.values():
            found += signal_names(v)
    elif isinstance(value, list):
        for v in value:
            found += signal_names(v) if not isinstance(v, str) else [v]
    return list(dict.fromkeys(found))


def plant_lvs_fault(sch: Path, mode: str) -> tuple:
    """A copy of the schematic beside it with its first MOS transistor left out ("missing") or
    made twice as wide ("size"); return the copy and what was changed."""
    lines = sch.read_text().splitlines(keepends=True)
    pattern = re.compile(r"^C \{[^}]*(nfet|pfet|nmos|pmos)[^}]*\.sym\}", re.I)
    for i, line in enumerate(lines):
        if not pattern.match(line):
            continue
        depth, end = 0, i
        for j in range(i, len(lines)):
            depth += lines[j].count("{") - lines[j].count("}")
            end = j
            if depth <= 0:
                break
        block = "".join(lines[i:end + 1])
        found = re.search(r"name=(\S+)", block)
        name = found.group(1) if found else "a transistor"
        if mode == "missing":
            changed, fault = "", f"without {name}"
        else:
            width = re.search(r"\bW=([0-9.]+)", block)
            if not width:
                continue
            value = float(width.group(1)) * 2
            changed = block[:width.start(1)] + f"{value:g}" + block[width.end(1):]
            fault = f"{name} twice as wide"
        # Same file name in a folder of its own, so the circuit keeps its name for the comparison.
        target = sch.parent / "planted" / sch.name
        target.parent.mkdir(exist_ok=True)
        target.write_text("".join(lines[:i]) + changed + "".join(lines[end + 1:]))
        return target, fault
    raise RuntimeError(f"no transistor to change in {sch}")


def slug(text: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")[:60]


def last_line(text: str) -> str:
    """The message that says most: the first line that reports an error, or else the last line."""
    lines = [line.strip() for line in text.strip().splitlines() if line.strip()]
    errors = [line for line in lines if line.lower().startswith("error") and "fatal" not in line]
    picked = errors[-1] if errors else (lines[-1] if lines else "no message")
    return picked[:200]


def summary(results: list, suite: str) -> str:
    rows = [f"## PDK checks: {suite}", "",
            "| Result | Check | Details | Time |", "|---|---|---|---|"]
    for r in results:
        if r.ok:
            mark = "pass" if not r.case.known else "pass (was a known failure)"
        else:
            mark = f"known failure: {r.case.known}" if r.case.known else "**FAIL**"
        rows.append(f"| {mark} | {r.case.name} | {r.detail.replace('|', '/')} | "
                    f"{r.seconds:.0f} s |")
    bad = [r for r in results if not r.ok and not r.case.known]
    rows += ["", f"{len(results) - len(bad)} of {len(results)} as expected."]
    return "\n".join(rows) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--suite", choices=["smoke", "full"], required=True)
    parser.add_argument("--work", default="pdk-checks-work", help="where designs are fetched")
    parser.add_argument("--out", default="pdk-checks-results", help="logs and the summary")
    parser.add_argument("--only", help="run only cases whose name contains this text")
    args = parser.parse_args()

    cli = os.environ.get("LUNARSCHEM_CLI", "target/release/lunarschem-cli")
    # Simulations run from the design's folder, where a relative path would not be found.
    if os.path.dirname(cli):
        cli = os.path.abspath(cli)
    pdk_root = Path(os.environ.get("PDK_ROOT", ""))
    work, out = Path(args.work).resolve(), Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    cases = smoke_cases() if args.suite == "smoke" else full_cases()
    if args.only:
        cases = [c for c in cases if args.only.lower() in c.name.lower()]

    runner = Runner(cli, pdk_root, work, out)
    needed = {v[1:].partition("/")[0] for c in cases for v in c.args.values()
              if isinstance(v, str) and v.startswith("@")}
    runner.fetch(sorted(needed))

    results = []
    for case in cases:
        print(f"::group::{case.name}", flush=True)
        result = runner.check(case)
        print(f"{'ok' if result.ok else 'FAILED'}: {result.detail} ({result.seconds:.0f} s)")
        print("::endgroup::", flush=True)
        results.append(result)

    text = summary(results, args.suite)
    print(text)
    (out / "summary.md").write_text(text)
    (out / "results.json").write_text(json.dumps(
        [{"check": r.case.name, "ok": r.ok, "known": r.case.known, "detail": r.detail,
          "seconds": round(r.seconds, 1)} for r in results], indent=2))
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as f:
            f.write(text)
    return 1 if any(not r.ok and not r.case.known for r in results) else 0


if __name__ == "__main__":
    sys.exit(main())
