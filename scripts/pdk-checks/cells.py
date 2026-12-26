#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Runs DRC, extraction and LVS on every cell of the installed PDKs with lunarschem-cli, and counts
what happened.

Cells come from the `.mag` files (SKY130, GF180MCU) or the GDS files (IHP). LVS runs where the PDK
ships a netlist naming the cell, its SPICE netlist before its CDL one. Takes over an hour on 30
cores; large memory cells reach the time limit.

    cargo build --release -p lunarschem-cli
    python3 scripts/pdk-checks/cells.py
    python3 scripts/pdk-checks/cells.py --only nand2 --checks lvs

Needs: PDK_ROOT (default ~/pdks), magic and netgen on PATH. Writes results.json and summary.md in
--out. The PDKs are not written to.
"""

import argparse
import collections
import glob
import json
import os
import re
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
CLI = str(Path(os.environ.get("LUNARSCHEM_CLI", REPO / "target/release/lunarschem-cli")).resolve())
ROOT = os.environ.get("PDK_ROOT", str(Path.home() / "pdks"))
PDKS = ("sky130A", "gf180mcuD", "ihp-sg13g2")


def cli(args, work, limit):
    """Exit code, parsed JSON and the last lines of stderr."""
    try:
        run = subprocess.run([CLI, *args, "--json"], cwd=work, capture_output=True, text=True,
                             errors="replace", timeout=limit + 60)
    except subprocess.TimeoutExpired:
        return -1, {}, "no answer within the time limit"
    try:
        report = json.loads(run.stdout)
    except ValueError:
        report = {}
    return run.returncode, report, " | ".join(run.stderr.strip().splitlines()[-2:])


def gds_cells(pdk, path, work):
    # A memory macro holds thousands of parts that are not cells of their own right.
    if "_sram/" in path:
        return [Path(path).stem]
    _, report, _ = cli(["layout", "inspect", path, "--pdk", pdk, "--pdk-root", ROOT, "--cells"],
                       work, 600)
    cells = report.get("cells") or report.get("cell_list") or []
    return [c["name"] if isinstance(c, dict) else c for c in cells] or [Path(path).stem]


def netlists(library):
    """Cell name in lower case to (netlist, name as written). SPICE wins over CDL."""
    found = {}
    files = sorted(glob.glob(f"{library}/cdl/*.cdl")) + sorted(glob.glob(f"{library}/spice/*.sp*"))
    for file in files:
        text = Path(file).read_text(errors="replace")
        for name in re.findall(r"(?im)^\s*\.subckt\s+(\S+)", text):
            found[name.lower()] = (file, name)
    return found


def layouts(pdk, work):
    """(library, layout file, cell, netlist or None) for every cell of a PDK."""
    for library in sorted(glob.glob(f"{ROOT}/{pdk}/libs.ref/*")):
        nets = netlists(library)
        if pdk.startswith("ihp"):
            cells = [(g, c) for g in sorted(glob.glob(f"{library}/gds/*.gds"))
                     for c in gds_cells(pdk, g, work)]
        else:
            cells = [(m, Path(m).stem) for m in sorted(glob.glob(f"{library}/mag/*.mag"))]
        for path, cell in cells:
            yield Path(library).name, path, cell, nets.get(cell.lower())


def check(job):
    kind, pdk, library, path, cell, netlist, work, limit = job
    args = [kind, path]
    if kind == "lvs":
        args += [netlist[0], "--schematic-cell", netlist[1]]
    if kind == "drc":
        args += ["--tool", "magic"]
    if path.endswith(".gds"):
        args += ["--cell", cell]
    args += ["--pdk", pdk, "--pdk-root", ROOT, "--timeout", str(limit)]
    code, report, error = cli(args, work, limit)
    why = " | ".join(report.get("problems") or []) or error
    if kind == "drc":
        result = {"clean": "clean", "violations": "violations"}.get(report.get("status"))
    elif kind == "pex":
        result = "complete" if code == 0 and report.get("complete") else None
    else:
        result = report.get("status") if report.get("status") in ("match", "mismatch") else None
    if result is None:
        for text, group in (("only in a GDSII file", "shapes only in GDS"),
                            ("time limit", "time limit"),
                            ("cell is empty", "empty cell"),
                            ("no devices", "no devices"),
                            ("wrote no netlist", "no netlist written")):
            if text in why:
                result = group
                break
        else:
            result = "other"
    return {"check": kind, "pdk": pdk, "library": library, "cell": cell, "layout": path,
            "result": result, "why": "" if result in ("clean", "complete", "match") else why[:500]}


def summary(results):
    count = collections.Counter((r["check"], r["pdk"], r["library"], r["result"]) for r in results)
    lines = ["| Check | PDK | Library | Result | Cells |", "|---|---|---|---|---|"]
    lines += [f"| {c} | {p} | {lib} | {res} | {n} |" for (c, p, lib, res), n in sorted(count.items())]
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--checks", default="drc,pex,lvs", help="which of drc, pex, lvs")
    parser.add_argument("--only", help="only cells whose name contains this text")
    parser.add_argument("--jobs", type=int, default=max(1, (os.cpu_count() or 2) // 2 - 2))
    parser.add_argument("--timeout", type=int, default=600, help="seconds for one check")
    parser.add_argument("--out", default="target/pdk-checks/cells")
    args = parser.parse_args()
    out = Path(args.out).resolve()
    work = out / "work"
    work.mkdir(parents=True, exist_ok=True)
    checks = args.checks.split(",")
    jobs = []
    for pdk in PDKS:
        if not Path(ROOT, pdk).is_dir():
            print(f"{pdk}: not in {ROOT}, left out")
            continue
        for library, path, cell, netlist in layouts(pdk, work):
            if args.only and args.only not in cell:
                continue
            # Single devices have model files and no netlist to compare a layout with.
            jobs += [(kind, pdk, library, path, cell, netlist, work, args.timeout)
                     for kind in checks
                     if kind != "lvs" or netlist and not library.endswith("_pr")]
    print(f"{len(jobs)} checks", flush=True)
    with ThreadPoolExecutor(args.jobs) as pool:
        results = []
        for done, result in enumerate(pool.map(check, jobs), 1):
            results.append(result)
            if done % 500 == 0 or done == len(jobs):
                print(f"{done}/{len(jobs)}", flush=True)
                (out / "results.json").write_text(json.dumps(results))
                (out / "summary.md").write_text(summary(results))


if __name__ == "__main__":
    main()
