# SPDX-License-Identifier: GPL-3.0-or-later
"""Build the e-book. Run: python3 build_kepub.py

The book is a draft: it has no cover, and the output is not committed."""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parent / "common"))
sys.dont_write_bytecode = True

import make_figures  # noqa: E402
from kepub import Book, build  # noqa: E402

BOOK = Book(
    root=ROOT,
    output=ROOT / "draft.kepub.epub",
    book_id="urn:uuid:5b1d0c5e-3f0a-4c53-8a53-6c0f3f1a7e42",
    title="From Schematic to Netlist",
    author="Lokesh S",
    year=2026,
    description="How a program turns a drawing into a circuit: which wires touch, how nets get their names, and how the result is written as SPICE, Verilog and VHDL. With worked examples in Rust, exercises and answers.",
    modified="2026-12-13T08:00:00Z",
    make_figures=make_figures.main,
    chapters=[
        ("ch01", "01_drawing_is_not_a_circuit.html", "1. A Drawing Is Not a Circuit"),
        ("ch02", "02_when_wires_touch.html", "2. When Do Two Wires Touch?"),
        ("ch03", "03_touching_to_nets.html", "3. From Touching to Nets"),
        ("ch04", "04_names.html", "4. Names"),
        ("ch05", "05_symbols_and_parameters.html", "5. Symbols and Parameters"),
        ("answers", "90_answers.html", "Appendix: Answers"),
    ],
)

if __name__ == "__main__":
    build(BOOK)
