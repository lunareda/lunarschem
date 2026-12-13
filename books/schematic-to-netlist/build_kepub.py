# SPDX-License-Identifier: GPL-3.0-or-later
"""Build the e-book. Run: python3 build_kepub.py"""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parent / "common"))
sys.dont_write_bytecode = True

import make_figures  # noqa: E402
from kepub import Book, build  # noqa: E402

AUTHOR = "Lokesh S"


def draw() -> None:
    make_figures.main()
    make_figures.cover(AUTHOR)


BOOK = Book(
    root=ROOT,
    output=ROOT.parent / "schematic-to-netlist.kepub.epub",
    book_id="urn:uuid:5b1d0c5e-3f0a-4c53-8a53-6c0f3f1a7e42",
    title="From Schematic to Netlist",
    author=AUTHOR,
    year=2026,
    description="How a program turns a drawing into a circuit: which wires touch, how nets get their names, and how the result is written as SPICE, Verilog and VHDL. With worked examples in Rust, exercises and answers.",
    modified="2026-12-13T08:00:00Z",
    make_figures=draw,
    cover_script=ROOT / "cover.svg",
    chapters=[
        ("preface", "00_preface.html", "Preface"),
        ("ch01", "01_drawing_is_not_a_circuit.html", "1. A Drawing Is Not a Circuit"),
        ("ch02", "02_when_wires_touch.html", "2. When Do Two Wires Touch?"),
        ("ch03", "03_touching_to_nets.html", "3. From Touching to Nets"),
        ("ch04", "04_names.html", "4. Names"),
        ("ch05", "05_symbols_and_parameters.html", "5. Symbols and Parameters"),
        ("ch06", "06_buses.html", "6. Buses"),
        ("ch07", "07_sheets_inside_sheets.html", "7. Sheets Inside Sheets"),
        ("ch08", "08_writing_spice.html", "8. Writing SPICE"),
        ("ch09", "09_verilog_and_vhdl.html", "9. Writing Verilog and VHDL"),
        ("ch10", "10_finding_mistakes.html", "10. Finding Mistakes Early"),
        ("ch11", "11_layout_match.html", "11. Does the Layout Match?"),
        ("answers", "90_answers.html", "Appendix: Answers"),
    ],
)

if __name__ == "__main__":
    build(BOOK)
