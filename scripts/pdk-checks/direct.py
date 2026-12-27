#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Runs Magic, KLayout and Netgen by themselves, without LunarSchem, on cells that `cells.py` has
checked, and lists where the two disagree. What both report comes from the PDK and the tools.

    python3 scripts/pdk-checks/direct.py target/pdk-checks/cells --sample 20

The argument is the `--out` folder of a `cells.py` run. `--sample` cells are taken from each library.
SKY130 DRC with Magic follows the steps of the PDK's `run_standard_drc.py`; GF180MCU and IHP ship no
such script, so the same steps without SKY130's merging of cells are used. KLayout runs the PDK's deck;
for SKY130 with `feol`, `beol` and `offgrid`, which the deck leaves off unless asked.

Needs what `cells.py` needs. Writes direct.json and direct.md into the folder.
"""

import argparse
import collections
import json
import os
import random
import re
import struct
import shutil
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import cells

ROOT = cells.ROOT


def tool(args, work, pdk, limit, stdin=None):
    env = dict(os.environ, PDK_ROOT=ROOT, PDK=pdk)
    try:
        run = subprocess.run(args, cwd=work, env=env, input=stdin, capture_output=True, text=True,
                             errors="replace", timeout=limit)
    except subprocess.TimeoutExpired:
        return None
    return run.stdout + run.stderr


def unlabelled(layout, cell):
    """The cells of a GDSII file that hold no text, apart from `cell`."""
    data, at, name, plain = Path(layout).read_bytes(), 0, "", {}
    while at + 4 <= len(data):
        length, record = struct.unpack(">HB", data[at:at + 3])
        if length < 4:
            break
        if record == 6:
            name = data[at + 4:at + length].rstrip(b"\0").decode(errors="replace")
            plain[name] = True
        elif record == 12:
            plain[name] = False
        at += length
    return [n for n, no_text in plain.items() if no_text and n != cell]


def magic(work, pdk, layout, cell, steps, limit, merge=""):
    """Loads a layout and runs `steps` on it. From GDSII, `merge` names what Magic merges while reading:
    "drc" as SKY130's DRC script does, "extract" every cell without text (Magic drops transistors whose
    contacts it reads apart)."""
    if layout.endswith(".gds"):
        before = ""
        if merge == "drc" and pdk.startswith("sky130"):
            before = "gds flatglob *__example_*\n"
        # A PDK may merge cells of some names (SKY130: `*_CDNS_*`); the checked cell would be left empty.
        before += f"foreach p [gds flatglob] {{ if {{[string match $p {{{cell}}}]}} {{ gds flatglob none }} }}\n"
        if merge == "drc" and pdk.startswith("sky130"):
            before += "gds flatten true\n"
        elif merge == "extract":
            names = [re.sub(r"([*?\[\]])", r"\\\1", n) for n in unlabelled(layout, cell)]
            before += "".join("gds flatglob {" + n + "}\n" for n in names)
        load = f"{before}gds ordering on\ngds read {{{layout}}}\nload {{{cell}}}\n"
    else:
        # The cell's own folder first: another library can hold a different cell of the same name.
        load = (f"path search \"{Path(layout).parent} [path search]\"\n"
                f"load {{{layout}}} -dereference\n")
    script = (f"{load}select top cell\nexpand\nputs \"BOX [box values]\"\n{steps}"
              "puts FINISHED\nquit -noprompt\n")
    rc = f"{ROOT}/{pdk}/libs.tech/magic/{pdk}.magicrc"
    log = tool(["magic", "-dnull", "-noconsole", "-rcfile", rc], work, pdk, limit, script)
    if log is None:
        return "time limit", ""
    if "FINISHED" not in log:
        return "failed", log
    if "BOX 0 0 1 1" in log:
        return "empty cell", log
    return None, log


def drc(work, pdk, layout, cell, limit):
    steps = ("drc euclidean on\ndrc style drc(full)\nbox values {*}[box values]\n"
             "box grow c 1um\ndrc check\ndrc catchup\n"
             "foreach {why boxes} [drc listall why] { puts \"RULE $why\" }\n")
    failed, log = magic(work, pdk, layout, cell, steps, limit, merge="drc")
    if failed == "empty cell":
        # The merging takes a checked cell of a few shapes, which has no parent.
        failed, log = magic(work, pdk, layout, cell, steps, limit)
    if failed:
        return {"result": failed, "rules": []}
    rules = sorted({line[5:].strip() for line in log.splitlines() if line.startswith("RULE ")})
    return {"result": "violations" if rules else "clean", "rules": rules}


def kdrc(work, pdk, layout, cell, limit):
    tech = Path(ROOT, pdk, "libs.tech/klayout")
    family = pdk.rstrip("ABCD")
    deck = next((str(tech / p) for p in (f"drc/{pdk}_mr.drc", f"drc/{pdk}.drc", f"tech/drc/{pdk}.drc",
                                         f"tech/drc/{family}.drc") if (tech / p).exists()), None)
    values = {"input": layout, "report": str(work / "report.lyrdb"), "log": str(work / "deck.log"),
              "topcell": cell, "top_cell": cell}
    if pdk.startswith("sky130"):
        values.update(feol="true", beol="true", offgrid="true")
    if pdk.startswith("gf180mcu"):
        values["variant"] = pdk
    args = [os.environ.get("KLAYOUT_BIN", "klayout"), "-b", "-r", deck]
    for name, value in values.items():
        args += ["-rd", f"{name}={value}"]
    if tool(args, work, pdk, limit) is None:
        return {"result": "time limit", "rules": []}
    try:
        found = ET.parse(work / "report.lyrdb").getroot()
    except (OSError, ET.ParseError):
        return {"result": "failed", "rules": []}
    rules = sorted({(item.findtext("category") or "").strip("'") for item in found.iter("item")})
    return {"result": "violations" if rules else "clean", "rules": rules}


def devices(netlist, top):
    """Transistors and other parts in `top`, counting each placed subcircuit's own."""
    parts, name = {}, None
    text = re.sub(r"\n\+", " ", Path(netlist).read_text(errors="replace"))
    for line in text.splitlines():
        words = line.split()
        if not words:
            continue
        head = words[0].lower()
        if head == ".subckt":
            name = words[1].lower()
            parts[name] = []
        elif head == ".ends":
            name = None
        elif name and head[0] in "xmdqr":
            plain = [w for w in words[1:] if "=" not in w]
            parts[name].append(plain[-1].lower() if plain else "")

    def count(n, depth):
        return sum(count(p, depth + 1) if p in parts and depth < 40 else 1 for p in parts.get(n, []))

    # Magic puts an `x` in front of a name that starts with a digit.
    return count(top.lower() if top.lower() in parts else "x" + top.lower(), 0)


EXTRACT = ("file mkdir ext\nextract path ./ext\nextract all\next2spice lvs\n"
           "ext2spice subcircuit top on\next2spice -p ./ext -o layout.spice\n")


def pex(work, pdk, layout, cell, limit):
    failed, _ = magic(work, pdk, layout, cell, EXTRACT, limit, merge="extract")
    if failed:
        return {"result": failed, "count": None}
    out = work / "layout.spice"
    if not out.exists():
        return {"result": "no netlist written", "count": None}
    count = devices(out, cell)
    return {"result": "complete" if count else "no devices", "count": count}


def lvs(work, pdk, layout, cell, netlist, limit):
    extracted = pex(work, pdk, layout, cell, limit)
    if extracted["result"] != "complete":
        return {"result": extracted["result"]}
    file, name = netlist
    setup = f"{ROOT}/{pdk}/libs.tech/netgen/{pdk}_setup.tcl"
    if not Path(setup).exists():
        setup = f"{ROOT}/{pdk}/libs.tech/netgen/setup.tcl"
    log = tool(["netgen", "-batch", "lvs", f"layout.spice {cell}", f"{file} {name}", setup, "comp.out"],
               work, pdk, limit)
    out = work / "comp.out"
    if log is None or not out.exists():
        return {"result": "time limit" if log is None else "failed"}
    text = out.read_text(errors="replace")
    ends = text.rsplit("Final result:", 1)[-1]
    good = "match uniquely" in ends and "failed pin matching" not in ends and "Property errors" not in text
    return {"result": "match" if good else "mismatch"}


def one(job):
    row, netlist, work_root, limit = job
    kind, pdk, cell, layout = row["check"], row["pdk"], row["cell"], row["layout"]
    if row["source"] == "gds" or kind == "kdrc" or layout.endswith(".gds"):
        layout = str(work_root / "gds" / pdk / row["library"] / f"{cell}.gds")
    with tempfile.TemporaryDirectory(dir="/tmp") as folder:
        work = Path(folder).resolve()
        if layout.endswith(".gds"):
            layout = shutil.copy(layout, work / "design.gds")
        args = (work, pdk, str(layout), cell) + ((netlist,) if kind == "lvs" else ()) + (limit,)
        found = {"drc": drc, "kdrc": kdrc, "pex": pex, "lvs": lvs}[kind](*args)
    return {**{k: row[k] for k in ("check", "pdk", "library", "cell", "source")},
            "app": row["result"], "tool": found["result"],
            "app_count": row.get("count"), "tool_count": found.get("count"),
            "app_rules": row.get("rules", []), "tool_rules": found.get("rules", [])}


def agrees(r):
    if r["app"] != r["tool"]:
        return False
    if r["check"] == "pex" and r["app"] == "complete":
        return r["app_count"] == r["tool_count"]
    return True


def report(results):
    tally = collections.defaultdict(collections.Counter)
    for r in results:
        key = r["check"], r["pdk"]
        tally[key]["cells"] += 1
        tally[key]["same" if agrees(r) else "different"] += 1
        if agrees(r) and r["check"].endswith("drc") and len(r["app_rules"]) != len(r["tool_rules"]):
            tally[key]["rules differ"] += 1
    lines = ["| Check | PDK | Cells | Same verdict | Different | Same verdict, other number of rules |",
             "|---|---|---|---|---|---|"]
    lines += [f"| {c} | {p} | {n['cells']} | {n['same']} | {n['different']} | {n['rules differ']} |"
              for (c, p), n in sorted(tally.items())]
    lines.append("")
    lines += [f"- {r['check']} {r['pdk']} {r['cell']}: LunarSchem {r['app']} {r['app_count'] or ''}, "
              f"tool {r['tool']} {r['tool_count'] or ''}" for r in results if not agrees(r)]
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("run", help="the --out folder of a cells.py run")
    parser.add_argument("--sample", type=int, default=20, help="cells from each library")
    parser.add_argument("--jobs", type=int, default=max(1, (os.cpu_count() or 2) // 2 - 2))
    parser.add_argument("--timeout", type=int, default=600)
    args = parser.parse_args()
    out = Path(args.run).resolve()
    rows = json.loads((out / "results.json").read_text())
    libraries = collections.defaultdict(set)
    for r in rows:
        libraries[r["pdk"], r["library"]].add(r["cell"])
    jobs = []
    for (pdk, library), names in sorted(libraries.items()):
        names = sorted(names)
        picked = set(random.Random(1).sample(names, min(args.sample, len(names))))
        netlists = cells.netlists(f"{ROOT}/{pdk}/libs.ref/{library}")
        jobs += [(r, netlists.get(r["cell"].lower()), out / "work", args.timeout) for r in rows
                 if (r["pdk"], r["library"]) == (pdk, library) and r["cell"] in picked]
    with ThreadPoolExecutor(args.jobs) as pool:
        results = list(pool.map(one, jobs))
    (out / "direct.json").write_text(json.dumps(results))
    (out / "direct.md").write_text(report(results))
    print(report(results))


if __name__ == "__main__":
    main()
