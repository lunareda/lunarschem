#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Runs DRC, extraction and LVS on every cell of the installed PDKs with lunarschem-cli, and counts
what happened.

Cells come from the `.mag` files (SKY130, GF180MCU) or the GDS files (IHP). A cell whose shapes the `.mag`
file does not hold is checked again from the library's GDSII file. A GDSII cell is cut out with the cells it
places, so that what Magic says it skipped is about that cell. A check that reaches the time limit runs once
more with `--retry-timeout`. `--compare-gds N` checks N cells from both files and lists where they disagree. LVS runs where the PDK
ships a netlist naming the cell, its SPICE netlist before its CDL one. Takes over an hour on 30
cores; large memory cells reach the time limit.

    cargo build --release -p lunarschem-cli
    python3 scripts/pdk-checks/cells.py
    python3 scripts/pdk-checks/cells.py --only nand2 --checks lvs

Needs: PDK_ROOT (default ~/pdks), magic, netgen and klayout on PATH. Where the installed KLayout cannot
run a PDK's rules, set KLAYOUT_BIN to `klayout-docker.sh`. Writes results.json and summary.md in
--out. The PDKs are not written to.
"""

import argparse
import collections
import glob
import json
import os
import random
import re
import struct
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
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


def gds_structures(path):
    """The head of a GDSII file, and for every cell its records and the cells it places."""
    data = Path(path).read_bytes()
    at, head, start, name, places, found = 0, None, 0, None, set(), {}
    while at + 4 <= len(data):
        size, record = struct.unpack_from(">HB", data, at)
        if size < 4:
            break
        text = lambda: data[at + 4:at + size].rstrip(b"\0").decode("latin-1")
        if record == 0x05:  # BGNSTR
            head = data[:at] if head is None else head
            start, places = at, set()
        elif record == 0x06:  # STRNAME
            name = text()
        elif record == 0x12:  # SNAME
            places.add(text())
        elif record == 0x07:  # ENDSTR
            found[name] = (start, at + size, places)
        at += size
    return data, head, found


def gds_index(library):
    """Cell name to the GDSII file that holds it: the library's own file first."""
    files = sorted(glob.glob(f"{library}/gds/*.gds"),
                   key=lambda f: (Path(f).stem != Path(library).name, f))
    index = {}
    for file in files:
        parsed = gds_structures(file)
        for name in parsed[2]:
            if name not in index or Path(file).stem == name:
                index[name] = parsed
    return index


def cut(index, cell, out):
    """Writes `cell` and everything it places to a GDSII file of its own. A cell may place cells that
    only another file of the library holds."""
    _, head, _ = index[cell]
    body, done, todo = [], set(), [(cell, index[cell])]
    while todo:
        name, parsed = todo.pop()
        data, _, found = parsed if name in parsed[2] else index.get(name, parsed)
        if name in done or name not in found:
            continue
        done.add(name)
        start, end, places = found[name]
        body.append(data[start:end])
        todo += [(n, (data, head, found)) for n in sorted(places)]
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(head + b"".join(reversed(body)) + struct.pack(">HBB", 4, 0x04, 0))


def run_one(kind, pdk, path, cell, netlist, work, limit):
    """What one check reported for one layout file."""
    args = [kind, path]
    if kind == "lvs":
        args += [netlist[0], "--schematic-cell", netlist[1]]
    if kind in ("drc", "kdrc"):
        args = ["drc", path, "--tool", "magic" if kind == "drc" else "klayout"]
    if path.endswith(".gds"):
        args += ["--cell", cell]
    args += ["--pdk", pdk, "--pdk-root", ROOT, "--timeout", str(limit)]
    code, report, error = cli(args, work, limit)
    why = " | ".join(report.get("problems") or []) or error
    if kind in ("drc", "kdrc"):
        result = {"clean": "clean", "violations": "violations"}.get(report.get("status"))
    elif kind == "pex":
        result = "complete" if code == 0 and report.get("complete") else None
    else:
        result = report.get("status") if report.get("status") in ("match", "mismatch") else None
    if result is None:
        for text, group in (("only in a GDSII file", "shapes only in GDS"),
                            ("time limit", "time limit"),
                            ("Wire width snapped", "shapes altered"),
                            ("cell is empty", "empty cell"),
                            ("no devices", "no devices"),
                            ("wrote no netlist", "no netlist written")):
            if text in why:
                result = group
                break
        else:
            result = "other"
    skipped = [n for n in report.get("notes") or [] if "skipped shapes" in n]
    return {"result": result, "why": "" if result in ("clean", "complete", "match") else why[:500],
            "skipped": skipped[0][:300] if skipped else "",
            # Violations or devices, to compare two runs by more than their verdict.
            "count": report.get("violations" if kind.endswith("drc") else "devices"),
            "rules": sorted({r.get("rule") or r.get("description", "") for r in report.get("rules") or []})}


def check(job):
    kind, pdk, library, path, cell, netlist, work, limit, retry, gds = job
    source = gds if path.endswith(".gds") and gds else path

    def go(file):
        report = run_one(kind, pdk, file, cell, netlist, work, limit)
        if report["result"] == "time limit" and retry > limit:
            report = run_one(kind, pdk, file, cell, netlist, work, retry)
        return report

    # The KLayout decks read GDSII only.
    if kind == "kdrc":
        source = gds
    report, used = go(source), source
    if report["result"] in ("shapes only in GDS", "empty cell") and gds:
        report, used = go(gds), gds
    return {"check": kind, "pdk": pdk, "library": library, "cell": cell, "layout": path,
            "source": "gds" if used.endswith(".gds") else "mag", **report}


def summary(results):
    count = collections.Counter(
        (r["check"], r["pdk"], r["library"],
         r["result"] + (" (shapes skipped)" if r["skipped"] else "")) for r in results)
    lines = ["| Check | PDK | Library | Result | Cells |", "|---|---|---|---|---|"]
    lines += [f"| {c} | {p} | {lib} | {res} | {n} |" for (c, p, lib, res), n in sorted(count.items())]
    return "\n".join(lines) + "\n"


def drc_tools(results):
    """What Magic and the KLayout deck each said about the same cell, and the rules behind it."""
    by_cell = collections.defaultdict(dict)
    for r in results:
        if r["check"] in ("drc", "kdrc"):
            by_cell[r["pdk"], r["library"], r["cell"]][r["check"]] = r
    both = collections.Counter()
    rules = collections.defaultdict(collections.Counter)
    for (pdk, _, _), v in by_cell.items():
        if len(v) == 2:
            said = tuple(v[k]["result"] for k in ("drc", "kdrc"))
            both[pdk, said] += 1
            for tool in ("drc", "kdrc"):
                if said[0] != said[1]:
                    rules[pdk, tool].update(v[tool]["rules"])
    lines = ["| PDK | Magic | KLayout | Cells |", "|---|---|---|---|"]
    lines += [f"| {p} | {m} | {k} | {n} |" for (p, (m, k)), n in sorted(both.items())]
    lines += ["", "Rules most often behind a disagreement:", ""]
    lines += [f"- {p} {t}: " + "; ".join(f"{name[:60]} ({n})" for name, n in c.most_common(6))
              for (p, t), c in sorted(rules.items()) if c]
    return "\n".join(lines) + "\n"


def comparison(results):
    """The cells where the `.mag` and the GDSII file of a cell did not give the same answer."""
    pairs = collections.defaultdict(dict)
    for r in results:
        pairs[r["check"], r["pdk"], r["library"], r["cell"]][r["source"]] = r
    both = {k: v for k, v in pairs.items() if len(v) == 2 and v["mag"]["result"] != "shapes only in GDS"}
    lines = ["| Check | PDK | Cells | Same result and count | Same result | Different |",
             "|---|---|---|---|---|---|"]
    tally = collections.defaultdict(collections.Counter)
    differ = []
    for (check, pdk, library, cell), v in sorted(both.items()):
        mag, gds = v["mag"], v["gds"]
        if mag["result"] != gds["result"]:
            tally[check, pdk]["different"] += 1
            differ.append(f"- {check} {pdk} {cell}: .mag {mag['result']}, GDSII {gds['result']}")
        else:
            tally[check, pdk]["count" if mag["count"] == gds["count"] else "result"] += 1
    lines += [f"| {c} | {p} | {sum(n.values())} | {n['count']} | {n['result']} | {n['different']} |"
              for (c, p), n in sorted(tally.items())]
    return "\n".join(lines + [""] + differ) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--checks", default="drc,kdrc,pex,lvs",
                        help="which of drc (Magic), kdrc (the PDK's KLayout deck), pex, lvs")
    parser.add_argument("--only", help="only cells whose name contains this text")
    parser.add_argument("--pdk", help="only this PDK")
    parser.add_argument("--library", help="only this library")
    parser.add_argument("--part", default="1/1", metavar="I/N", help="only the I-th of N equal batches")
    parser.add_argument("--jobs", type=int, default=max(1, (os.cpu_count() or 2) // 2 - 2))
    parser.add_argument("--timeout", type=int, default=600, help="seconds for one check")
    parser.add_argument("--retry-timeout", type=int, default=1800,
                        help="seconds for a check that reached --timeout; 0 does not run it again")
    parser.add_argument("--compare-gds", type=int, default=0, metavar="N",
                        help="check N cells of each .mag PDK from both files instead of all cells")
    parser.add_argument("--out", default="target/pdk-checks/cells")
    args = parser.parse_args()
    out = Path(args.out).resolve()
    work = out / "work"
    work.mkdir(parents=True, exist_ok=True)
    checks = args.checks.split(",")
    jobs = []
    for pdk in PDKS:
        if args.pdk and pdk != args.pdk:
            continue
        if not Path(ROOT, pdk).is_dir():
            print(f"{pdk}: not in {ROOT}, left out")
            continue
        index, cells = {}, []
        for library, path, cell, netlist in layouts(pdk, work):
            if args.only and args.only not in cell or args.library and library != args.library:
                continue
            if library not in index:
                index[library] = gds_index(f"{ROOT}/{pdk}/libs.ref/{library}")
            cells.append((library, path, cell, netlist))
        if args.compare_gds:
            if pdk.startswith("ihp"):
                continue
            # Only cells the .mag file holds can be compared, so take more than asked and filter.
            cells = [c for c in cells if c[2] in index[c[0]]]
            random.Random(1).shuffle(cells)
            cells = cells[:args.compare_gds]
        part, parts = map(int, args.part.split("/"))
        for library, path, cell, netlist in cells[part - 1::parts]:
            gds = None
            if cell in index[library]:
                gds = work / "gds" / pdk / library / f"{cell}.gds"
                cut(index[library], cell, gds)
                gds = str(gds)
            # Single devices have model files and no netlist to compare a layout with.
            kinds = [k for k in checks if (k != "lvs" or netlist and not library.endswith("_pr"))
                     and (k != "kdrc" or gds)]
            for kind in kinds:
                common = (kind, pdk, library, path, cell, netlist, work, args.timeout, args.retry_timeout)
                if args.compare_gds:
                    # The .mag run without a fallback, and the GDSII run by itself.
                    if gds:
                        jobs += [common + (None,), (kind, pdk, library, gds, *common[4:], None)]
                else:
                    jobs.append(common + (gds,))
    print(f"{len(jobs)} checks", flush=True)
    start = time.time()
    with ThreadPoolExecutor(args.jobs) as pool, open(out / "progress.log", "w") as progress:
        waiting = {pool.submit(check, job): at for at, job in enumerate(jobs)}
        found = {}
        for done, job in enumerate(as_completed(waiting), 1):
            result = found[waiting[job]] = job.result()
            # One line for each check as it ends, so that a run can be followed and stopped early.
            line = f"{done}/{len(jobs)} {time.time() - start:.0f}s {result['check']} {result['result']} {result['cell']}"
            print(line, file=progress, flush=True)
            if result["result"] not in ("clean", "violations", "match", "mismatch", "complete", "no devices"):
                print(f"ODD {line}: {result['why'][:200]}", flush=True)
            if done % 500 == 0 or done == len(jobs):
                results = [found[at] for at in sorted(found)]
                print(f"{done}/{len(jobs)}", flush=True)
                (out / "results.json").write_text(json.dumps(results))
                (out / "summary.md").write_text(summary(results))
                if "kdrc" in checks:
                    (out / "drc-tools.md").write_text(drc_tools(results))
                if args.compare_gds:
                    (out / "compare.md").write_text(comparison(results))


if __name__ == "__main__":
    main()
