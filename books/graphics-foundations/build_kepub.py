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

BOOK = Book(
    root=ROOT,
    output=ROOT.parent / "graphics-foundations.kepub.epub",
    book_id="urn:uuid:f4e8c210-7b6a-4f19-9a3e-0192837465af",
    title="Foundations of 2D CAD, Schematic Graphics & Rust UI",
    author="Lokesh S",
    year=2026,
    description="How a schematic editor draws: pixels, coordinates, the camera, placing symbols, finding what was clicked, exporting SVG and PNG, and the window, commands and undo around the canvas. With worked examples in Rust, exercises and answers.",
    modified="2026-12-13T08:00:00Z",
    make_figures=make_figures.main,
    cover_script=ROOT / "render_cover.swift",
    chapters=[
        ("preface", "00_preface.html", "Preface"),
        ("ch01", "01_pixels_vectors_pipeline.html", "1. From Shapes to Pixels"),
        ("ch02", "02_coordinates_and_bounds.html", "2. Coordinates and Boxes"),
        ("ch03", "03_camera_math.html", "3. The Camera"),
        ("ch04", "04_vectors_matrices_transforms.html", "4. Placing Symbols"),
        ("ch05", "05_arcs_curves_hittesting.html", "5. Arcs, Wires and Clicks"),
        ("ch06", "06_schematic_graphics_palettes.html", "6. Drawing a Schematic"),
        ("ch07", "07_rust_for_graphics.html", "7. Rust for Drawing Code"),
        ("ch08", "08_offscreen_svg_and_tiny_skia.html", "8. Drawing Without a Window"),
        ("ch09", "09_drawing_in_a_window.html", "9. Drawing in a Window"),
        ("ch10", "10_editor_around_canvas.html", "10. An Editor Around the Canvas"),
        ("appendix", "11_solutions_and_reference.html", "Appendix: Answers and Formulas"),
    ],
)

if __name__ == "__main__":
    build(BOOK)
