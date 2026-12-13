# SPDX-License-Identifier: GPL-3.0-or-later
"""Small SVG drawing helper shared by the books."""

from __future__ import annotations

import math
from html import escape
from pathlib import Path

BLUE, GREEN, RED, ORANGE, GREY, BLACK = "#0066CC", "#007A3D", "#CC1A1A", "#C86400", "#777777", "#000000"
LBLUE, LGREEN, LGREY = "#EEF6FF", "#EEFBF3", "#EEEEEE"


class Fig:
    def __init__(self, out: Path, name: str, height: int) -> None:
        self.out, self.name, self.h, self.parts = out, name, height, []

    def rect(self, x, y, w, h, fill="none", stroke=BLACK, sw=2, rx=0, dash=None):
        d = f' stroke-dasharray="{dash}"' if dash else ""
        self.parts.append(f'<rect x="{x:.2f}" y="{y:.2f}" width="{w:.2f}" height="{h:.2f}" rx="{rx}" fill="{fill}" stroke="{stroke}" stroke-width="{sw}"{d}/>')

    def line(self, a, b, stroke=BLACK, sw=2, dash=None, cap="round"):
        d = f' stroke-dasharray="{dash}"' if dash else ""
        self.parts.append(f'<line x1="{a[0]:.2f}" y1="{a[1]:.2f}" x2="{b[0]:.2f}" y2="{b[1]:.2f}" stroke="{stroke}" stroke-width="{sw}" stroke-linecap="{cap}"{d}/>')

    def poly(self, pts, fill="none", stroke=BLACK, sw=2, closed=True, dash=None, opacity=1):
        d = f' stroke-dasharray="{dash}"' if dash else ""
        p = " ".join(f"{x:.2f},{y:.2f}" for x, y in pts)
        self.parts.append(f'<{"polygon" if closed else "polyline"} points="{p}" fill="{fill}" stroke="{stroke}" stroke-width="{sw}" stroke-linejoin="round" opacity="{opacity}"{d}/>')

    def dot(self, p, r=6, fill=BLACK, stroke="none", sw=0):
        self.parts.append(f'<circle cx="{p[0]:.2f}" cy="{p[1]:.2f}" r="{r}" fill="{fill}" stroke="{stroke}" stroke-width="{sw}"/>')

    def text(self, x, y, s, size=15, anchor="middle", bold=False, mono=False, fill=BLACK):
        fam = "Courier New, monospace" if mono else "Helvetica, Arial, sans-serif"
        w = ' font-weight="bold"' if bold else ""
        self.parts.append(f'<text x="{x:.2f}" y="{y:.2f}" font-family="{fam}" font-size="{size}"{w} fill="{fill}" text-anchor="{anchor}">{escape(s)}</text>')

    def arrow(self, a, b, stroke=BLACK, sw=2.5, head=10):
        dx, dy = b[0] - a[0], b[1] - a[1]
        n = math.hypot(dx, dy)
        ux, uy = dx / n, dy / n
        base = (b[0] - ux * head, b[1] - uy * head)
        self.line(a, base, stroke, sw, cap="butt")
        self.poly([b, (base[0] - uy * head * 0.45, base[1] + ux * head * 0.45),
                   (base[0] + uy * head * 0.45, base[1] - ux * head * 0.45)], stroke, stroke, 0)

    def panel(self, y, h, title, colour=BLACK, x=12, w=576):
        self.rect(x, y, w, h, "#FFFFFF", colour, 2, 8)
        if title:
            self.text(x + 14, y + 25, title, 16, "start", True)

    def save(self):
        (self.out / f"{self.name}.svg").write_text(
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 600 {self.h}">\n'
            f'<rect x="0" y="0" width="600" height="{self.h}" fill="#FFFFFF" stroke="none"/>\n' + "\n".join(self.parts) + "\n</svg>\n",
            encoding="utf-8")
