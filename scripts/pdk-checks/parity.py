#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Simulates every testbench the PDKs ship, with ferroschem-cli and with xschem + ngspice, and fails
when one does worse than in parity-baseline.json.

A testbench is `same` (the reference's numbers), `runs` (nothing to compare: random, or the reference
fails), `differs`, `fails`, or `fails-both`. The netlists are compared too. The example projects
beside this repository are run as well, when they are there.

    cargo build --release -p ferroschem-cli
    python3 scripts/pdk-checks/parity.py            # check
    python3 scripts/pdk-checks/parity.py --update   # record a result that is meant to change

Needs: PDK_ROOT (default ~/pdks), xschem and ngspice on PATH, and, where the PDK's compiled models
are of another system, OpenVAF (OPENVAF_BIN, or openvaf-r on PATH). The PDKs are not written to:
runs work on copies in --work.
"""

import argparse
import json
import os
import re
import shutil
import struct
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
BASELINE = Path(__file__).with_name("parity-baseline.json")
# Folder of testbenches, and the start-up file xschem users run ngspice with.
PDKS = {
    "sky130A": ("sky130_tests", "libs.tech/ngspice/spinit"),
    "gf180mcuD": ("tests", None),
    "ihp-sg13g2": ("sg13g2_tests", "libs.tech/ngspice/.spiceinit"),
}
RANK = {"same": 3, "runs": 2, "differs": 1, "fails": 0, "fails-both": 0}
ERR = re.compile(
    r"(?im)^(error on line|error:|fatal|.*unknown subckt|.*could not find|.*unknown parameter|"
    r".*no such|.*simulation interrupted|.*run simulation\(s\) aborted)"
)


def loads_here(path):
    head = path.read_bytes()[:4]
    if sys.platform == "darwin":
        return head in (b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe")
    return head == b"\x7fELF"


def mirror(src, dst, copy=()):
    """`dst` as links to `src`, except the folders in `copy`, which are real and may be written."""
    dst.mkdir(parents=True, exist_ok=True)
    for entry in src.iterdir():
        inside = [c[1:] for c in copy if c[0] == entry.name]
        if not inside:
            (dst / entry.name).symlink_to(entry)
        elif () in inside:
            shutil.copytree(entry, dst / entry.name, symlinks=True)
        else:
            mirror(entry, dst / entry.name, inside)


def scratch(pdk_root, work, name):
    """A copy of the PDK that xschem and the reference run may write into."""
    dst = work / "pdks" / name
    shutil.rmtree(dst, ignore_errors=True)
    osdi = ("libs.tech", "ngspice", "osdi")
    copy = [("libs.tech", "xschem")]
    foreign = [p for p in (pdk_root / name).joinpath(*osdi).glob("*.osdi") if not loads_here(p)]
    if foreign:
        copy.append(osdi)
    mirror(pdk_root / name, dst, copy)
    compiler = os.environ.get("OPENVAF_BIN") or shutil.which("openvaf-r") or shutil.which("openvaf")
    for library in foreign:
        source = next((pdk_root / name / "libs.tech/verilog-a").glob(f"*/{library.stem}.va"), None)
        if source is None:
            continue
        if not compiler:
            sys.exit(f"{library.name} is built for another system: set OPENVAF_BIN to compile it")
        target = dst.joinpath(*osdi, library.name)
        subprocess.run([compiler, "-D__NGSPICE__", str(source), "-o", str(target)], check=True,
                       capture_output=True)


def plots(path):
    """The plots of a raw file as (name, {vector: values})."""
    data = open(path, 'rb').read()
    out, at = [], 0
    while True:
        cut = data.find(b'Binary:\n', at)
        if cut < 0:
            return out
        head = data[at:cut].decode('latin-1')
        field = lambda k: re.search(k + r':[ \t]*(.*)', head).group(1).strip()
        nv, np_ = int(field('No. Variables')), int(field('No. Points'))
        complex_ = 'complex' in field('Flags')
        names = [l.split()[1].lower() for l in head.split('Variables:\n')[-1].splitlines()[:nv]]
        per = 2 if complex_ else 1
        size = nv * np_ * per * 8
        body = data[cut + 8:cut + 8 + size]
        v = struct.unpack('%dd' % (len(body) // 8), body)
        out.append((field('Plotname'), {n: v[i * per::nv * per] for i, n in enumerate(names)}))
        at = cut + 8 + size


def compare(refs, ours):
    """Every plot of the reference against the same one of ours, in order."""
    a = [p for r in refs for p in plots(r)]
    b = plots(ours)
    if not a:
        return None
    if len(a) != len(b):
        return f'differ 1 at plot count: xschem {len(a)}, ferroschem {len(b)}'
    seen, worst, where = 0, 0.0, ''
    for i, ((name, va), (other, vb)) in enumerate(zip(a, b)):
        rows = len(next(iter(va.values())))
        if name != other or rows != len(next(iter(vb.values()))):
            return f'differ 1 at plot {i}: {name} {rows} rows against {other}'
        for n, x in va.items():
            # A device current in an AC plot is not computed by either.
            if n not in vb or '@' in n and name.startswith('AC'):
                continue
            y = vb[n]
            floor = 1e-9 if n.startswith('i(') or n.endswith('#branch') else 1e-6
            scale = max(max(map(abs, x), default=0), max(map(abs, y), default=0))
            d = max((abs(p - q) for p, q in zip(x, y)), default=0)
            seen += 1
            if d > floor and d / max(scale, 1e-30) > worst:
                worst, where = d / max(scale, 1e-30), f'plot {i} {name}: {n}'
    if not seen:
        return None
    return 'equal' if worst <= 2e-3 else f'differ {worst:.2g} at {where}'


def with_writes(net, out):
    """A control block that writes nothing gets the writes FerroSchem adds, to have a reference."""
    lines = open(net).read().split('\n')
    control, any_write = False, False
    for l in lines:
        w = l.split()
        if w and w[0].lower() == '.control': control = True
        elif w and w[0].lower() == '.endc': control = False
        elif control and w and w[0].lower() == 'write': any_write = True
    if any_write:
        return net
    res, control = [], False
    for l in lines:
        res.append(l)
        w = l.split()
        first = w[0].lower() if w else ''
        if first == '.control':
            control = True
            res.append('set appendwrite')
        elif first == '.endc':
            control = False
        elif control and first in ('ac', 'dc', 'noise', 'op', 'run', 'sp', 'tf', 'tran'):
            res.append('write added.raw')
    open(out, 'w').write('\n'.join(res))
    return out


def normal(path):
    lines = []
    for l in open(path, errors='replace').read().splitlines():
        if l.startswith('+') and lines:
            lines[-1] += ' ' + l[1:]
        else:
            lines.append(l)
    return sorted(' '.join(l.split()).lower() for l in lines if l.split() and not l.startswith('*'))


def outcome(ours, ref, values):
    if not ours:
        return "fails" if ref else "fails-both"
    if values == "equal":
        return "same"
    return "differs" if str(values).startswith("differ") else "runs"


def one(job):
    cli, work, pdk, sch = job
    root = work / "pdks"
    x = root / pdk / "libs.tech/xschem"
    n = sch.stem
    d = work / "runs" / pdk / n
    shutil.rmtree(d, ignore_errors=True)
    (d / "ref").mkdir(parents=True)
    env = {**os.environ, "PDK": pdk, "PDK_ROOT": str(root)}
    rc = ["--rcfile", str(x / "xschemrc")]
    subprocess.run(["xschem", "-x", "-q", "-n", "-s", *rc, "-o", str(d / "ref"), str(sch)],
                   cwd=d, env=env, capture_output=True, timeout=120)
    net = d / "ref" / f"{n}.spice"
    if not net.exists():
        return None
    lines = normal(net)
    if not any(re.match(r"\.?(tran|dc|ac|op|noise|sp|control)\b", line) for line in lines):
        return None
    result = {"key": f"{pdk}/{n}"}
    subprocess.run([str(cli), "netlist", str(sch), *rc, "-o", str(d / "net.spice")],
                   cwd=sch.parent, env=env, capture_output=True, timeout=120)
    result["netlist"] = (d / "net.spice").exists() and normal(d / "net.spice") == lines
    try:
        run = subprocess.run([str(cli), "sim", str(sch), *rc, "--timeout", "400", "--raw-out",
                              str(d / "o.raw")], cwd=sch.parent, env=env, capture_output=True,
                             timeout=500)
        ours = run.returncode == 0 and (d / "o.raw").exists()
    except subprocess.TimeoutExpired:
        ours = False
    # The reference: xschem's netlist in plain ngspice, with the PDK's start-up file.
    run_env = {**env, "HOME": str(d / "ref"), "SPICE_USERINIT_DIR": str(d / "ref")}
    init = PDKS[pdk][1]
    if init:
        shutil.copy(root / pdk / init, d / "ref/.spiceinit")
    text = net.read_text(errors="replace")
    # An IHP launcher writes this file before it simulates.
    for inc in re.findall(r"(?im)^\.include\s+(\S+\.save)", text):
        (d / "ref" / os.path.basename(inc)).write_text(".save all\n")
    deck = with_writes(str(net), str(d / "ref" / f"{n}.written.spice"))
    try:
        ref = subprocess.run(["ngspice", "-b", deck, "-r", str(d / "ref/r.raw")], cwd=d / "ref",
                             env=run_env, capture_output=True, text=True, errors="replace",
                             timeout=300)
        ref_ok = ref.returncode == 0 and not ERR.search(ref.stdout + ref.stderr)
    except subprocess.TimeoutExpired:
        ref_ok = False
    random = re.search(r"agauss|gauss\(|aunif|unif\(|trnoise|trrandom|_mm\b|mc_|_stat",
                       " ".join(lines) + n)
    values = None
    if ours and ref_ok and not random:
        own = sorted((p for p in (d / "ref").glob("*.raw") if p.name != "r.raw"),
                     key=lambda p: p.stat().st_mtime)
        values = compare(own or [p for p in [d / "ref/r.raw"] if p.exists()], d / "o.raw")
    result["status"] = outcome(ours, ref_ok, values)
    # Results can be gigabytes; the logs and netlists stay.
    for raw in d.rglob("*.raw"):
        raw.unlink()
    return result


def example(job):
    cli, pdk_root, project, bench = job
    env = {**os.environ, "PDK": "sky130A", "PDK_ROOT": str(pdk_root)}
    out = project / f"{bench.stem}.raw"
    try:
        run = subprocess.run([str(cli), "sim", f"tb/{bench.name}", "--timeout", "600", "--raw-out",
                              str(out)], cwd=project, env=env, capture_output=True, timeout=700)
        status = "runs" if run.returncode == 0 and out.exists() else "fails"
    except subprocess.TimeoutExpired:
        status = "fails"
    out.unlink(missing_ok=True)
    return {"key": f"examples/{project.name}/{bench.stem}", "status": status, "netlist": None}


def worse(was, now):
    """Why `now` is worse than `was`, or None."""
    if now is None:
        return "was not run"
    if RANK[now["status"]] < RANK[was["status"]]:
        return f"was {was['status']}, now {now['status']}"
    if was["netlist"] and not now["netlist"]:
        return "the netlist no longer matches xschem's"
    return None


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--update", action="store_true", help="record these results as the baseline")
    parser.add_argument("--only", default="", help="only testbenches whose name contains this text")
    parser.add_argument("--work", default=REPO / "target/pdk-parity", type=Path)
    parser.add_argument("--cli", default=REPO / "target/release/ferroschem-cli", type=Path)
    parser.add_argument("--examples", default=REPO.parent / "ferroschem-examples", type=Path)
    parser.add_argument("--jobs", default=6, type=int)
    args = parser.parse_args()
    work, cli = args.work.resolve(), args.cli.resolve()
    pdk_root = Path(os.environ.get("PDK_ROOT") or Path.home() / "pdks").resolve()
    for tool in ("xschem", "ngspice"):
        if not shutil.which(tool):
            sys.exit(f"{tool} is not on PATH")
    if not cli.exists():
        sys.exit(f"{cli} is not built")
    present = [p for p in PDKS if (pdk_root / p).is_dir()]
    if not present:
        sys.exit(f"no PDK under {pdk_root}")

    jobs, sections = [], []
    for pdk in present:
        scratch(pdk_root, work, pdk)
        folder = work / "pdks" / pdk / "libs.tech/xschem" / PDKS[pdk][0]
        jobs += [(cli, work, pdk, s) for s in sorted(folder.glob("*.sch")) if args.only in s.stem]
        sections.append(pdk)
    projects = []
    if args.examples.is_dir() and "sky130A" in present:
        copy = work / "examples"
        shutil.rmtree(copy, ignore_errors=True)
        shutil.copytree(args.examples, copy, ignore=shutil.ignore_patterns(".git"))
        projects = [(cli, pdk_root, b.parent.parent, b) for b in sorted(copy.glob("*/tb/tb_*.fsch"))
                    if args.only in b.stem]
        sections.append("examples")

    with ThreadPoolExecutor(args.jobs) as pool:
        found = [r for r in pool.map(one, jobs) if r]
        found += pool.map(example, projects)
    results = {r["key"]: {"status": r["status"], "netlist": r["netlist"]} for r in found}

    for section in sections:
        here = [r["status"] for k, r in results.items() if k.startswith(section + "/")]
        counts = ", ".join(f"{here.count(s)} {s}" for s in RANK if s in here)
        print(f"{section}: {len(here)} testbenches: {counts}")
    sources = {p: (pdk_root / p / "SOURCES").read_text().strip()
               for p in present if (pdk_root / p / "SOURCES").is_file()}
    baseline = json.loads(BASELINE.read_text()) if BASELINE.exists() else {}
    if args.update:
        kept = {k: v for k, v in baseline.get("results", {}).items()
                if k.split("/")[0] not in sections or args.only not in k}
        record = {"pdks": {**baseline.get("pdks", {}), **sources},
                  "results": dict(sorted({**kept, **results}.items()))}
        BASELINE.write_text(json.dumps(record, indent=1) + "\n")
        print(f"recorded in {BASELINE.name}")
        return 0
    if not baseline:
        sys.exit("there is no baseline yet: run with --update")
    for name, source in sources.items():
        if baseline["pdks"].get(name, source) != source:
            print(f"note: {name} is another version than the baseline was recorded with")
    expected = {k: v for k, v in baseline["results"].items()
                if k.split("/")[0] in sections and args.only in k}
    bad = [(k, why) for k, was in expected.items() if (why := worse(was, results.get(k)))]
    for key, why in bad:
        print(f"WORSE  {key}: {why}")
    for key, now in results.items():
        was = baseline["results"].get(key)
        if was is None or RANK[now["status"]] > RANK[was["status"]]:
            print(f"better or new  {key}: {now['status']} (record with --update)")
    print(f"{len(expected) - len(bad)} of {len(expected)} as recorded or better")
    return 1 if bad or not expected else 0


if __name__ == "__main__":
    sys.exit(main())
