# SPDX-License-Identifier: GPL-3.0-or-later
"""Build a design and run one cocotb test file with cocotb's own runner.

Started by FerroSchem in a run folder. It reads `ferroschem_cocotb.json` there and writes
`ferroschem_results.json`: one entry for each test in the file.
"""

import json
import shutil
import sys
import xml.etree.ElementTree as ET
from pathlib import Path


def main() -> int:
    try:
        from cocotb_tools.runner import get_runner
    except ImportError:
        print(f"error: cocotb 2 is not installed for {sys.executable}. "
              f"Install it with: {sys.executable} -m pip install cocotb")
        return 3
    job = json.loads(Path("ferroschem_cocotb.json").read_text(encoding="utf-8"))
    here = Path.cwd()
    sys.path.insert(0, str(here / Path(job["test"]).parent))
    results = here / "ferroschem_results.xml"
    runner = get_runner(job["simulator"])
    runner.build(
        sources=[here / source for source in job["sources"]],
        includes=[here / folder for folder in job["include_dirs"]],
        defines=job["defines"],
        hdl_toplevel=job["top"],
        build_args=job["build_args"],
        build_dir=here / "sim_build",
        timescale=("1ns", "1ps") if job["simulator"] != "ghdl" else None,
        waves=job["simulator"] != "ghdl",
        always=True,
    )
    # `--wave` would write GHDL's own format, which only its own viewer reads.
    kind = Path(job["dump"]).suffix.lstrip(".")
    wave = f"--{kind}={here / job['dump']}"
    try:
        runner.test(
            hdl_toplevel=job["top"],
            test_module=Path(job["test"]).stem,
            test_dir=here,
            build_dir=here / "sim_build",
            results_xml=str(results),
            plusargs=[wave] if job["simulator"] == "ghdl" else [],
            waves=job["simulator"] != "ghdl",
        )
    except (SystemExit, RuntimeError) as problem:
        # A failed test ends here as well. What failed is in the results.
        if not results.is_file():
            print(f"error: {problem}")
            return 1

    cases = []
    for case in ET.parse(results).getroot().iter("testcase"):
        bad = [child for child in case if child.tag in ("failure", "error")]
        words = [part for child in bad for part in (child.get("message"), child.text) if part]
        cases.append({
            "name": case.get("name", "?"),
            "ok": not bad,
            "skipped": case.find("skipped") is not None,
            "message": words[0].strip() if words else "",
        })
    Path("ferroschem_results.json").write_text(json.dumps(cases), encoding="utf-8")

    dumps = [p for ext in ("fst", "vcd") for p in here.rglob(f"*.{ext}")]
    if dumps and not (here / job["dump"]).exists():
        shutil.move(dumps[0], here / job["dump"])
    return 0


if __name__ == "__main__":
    sys.exit(main())
