# SPDX-License-Identifier: GPL-3.0-or-later
"""Draw the book's figures as SVG. Connections are worked out with the rule in the text."""

from __future__ import annotations

import math
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parent / "common"))

from figures import BLACK, BLUE, GREEN, GREY, RED, Fig  # noqa: E402

OUT = ROOT / "images"
TOLERANCE = 1e-4


def distance(p, w):
    (ax, ay), (bx, by) = w
    dx, dy = bx - ax, by - ay
    n = dx * dx + dy * dy
    t = min(1.0, max(0.0, ((p[0] - ax) * dx + (p[1] - ay) * dy) / n)) if n else 0.0
    return math.hypot(p[0] - ax - t * dx, p[1] - ay - t * dy)


def on_wire(p, w):
    return distance(p, w) <= TOLERANCE


def wires_touch(v, w):
    return any(on_wire(p, w) for p in v) or any(on_wire(p, v) for p in w)


def connected(wires):
    """Whether all the wires end up joined, directly or through each other."""
    seen, todo = {0}, [0]
    while todo:
        i = todo.pop()
        for j in range(len(wires)):
            if j not in seen and wires_touch(wires[i], wires[j]):
                seen.add(j)
                todo.append(j)
    return len(seen) == len(wires)


def fig01():
    # Each case: title, wires, expected answer, dot.
    cases = [
        ("Corner", [((-50, 20), (20, 20)), ((20, 20), (20, -35))], True, None),
        ("T", [((-50, 20), (50, 20)), ((0, 20), (0, -35))], True, (0, 20)),
        ("Crossing", [((-50, 0), (50, 0)), ((0, -38), (0, 38))], False, None),
        ("Two ends on a third", [((0, -38), (0, 38)), ((-50, 0), (0, 0)), ((0, 0), (50, 0))], True, (0, 0)),
        ("Overlap", [((-50, 0), (20, 0)), ((-15, 0), (50, 0))], True, None),
        ("Near miss", [((-50, 20), (50, 20)), ((0, 9), (0, -35))], False, None),
    ]
    f = Fig(OUT, "fig01_touch_cases", 440)
    for n, (title, wires, want, dot) in enumerate(cases):
        assert connected(wires) == want, title
        x, y = 12 + (n % 3) * 195, 10 + (n // 3) * 215
        colour = GREEN if want else RED
        f.rect(x, y, 186, 205, "#FFFFFF", colour, 2, 8)
        f.text(x + 93, y + 25, title, 15, bold=True)
        c = (x + 93, y + 100)
        for i, w in enumerate(wires):
            a, b = [(c[0] + p[0] * 1.4, c[1] + p[1] * 1.4) for p in w]
            over = title == "Overlap" and i == 1
            f.line(a, b, "#66A8E8" if over else BLUE, 3 if over else 5 if title == "Overlap" else 4)
        if dot:
            f.dot((c[0] + dot[0] * 1.4, c[1] + dot[1] * 1.4), 7, BLUE)
        for w in wires:
            for p in w:
                f.dot((c[0] + p[0] * 1.4, c[1] + p[1] * 1.4), 4, "#FFFFFF", BLACK, 1.5)
        f.text(x + 93, y + 191, "connected" if want else "not connected", 14, fill=colour)
    f.save()


WIRES = [((80, 60), (80, 140)), ((40, 100), (80, 100)), ((120, 90), (120, 110)), ((120, 100), (160, 100))]
PARTS = [(100, 60), (100, 140)]
PINS = [(-20, 0), (20, -30), (20, 30)]
SUPPLY, GROUND = (120, 30), (120, 170)


def fig02():
    placed = [[(o[0] + p[0], o[1] + p[1]) for p in PINS] for o in PARTS]
    assert placed[0][1] == SUPPLY and placed[1][2] == GROUND
    assert all(on_wire(t[0], WIRES[0]) for t in placed)
    assert on_wire(placed[0][2], WIRES[2]) and on_wire(placed[1][1], WIRES[2])
    s = 2.6
    at = lambda p: (300 + (p[0] - 100) * s, 22 + (p[1] - 5) * s)  # noqa: E731
    f = Fig(OUT, "fig02_inverter", 530)
    for n, (ox, oy) in enumerate(PARTS):
        q = lambda x, y: at((ox + x, oy + y))  # noqa: E731
        f.line(q(-20, 0), q(-9 if n == 0 else -2, 0), BLACK, 2.5)
        if n == 0:
            f.dot(q(-5.5, 0), 3.5 * s, "#FFFFFF", BLACK, 2.5)
        f.line(q(-2, -14), q(-2, 14), BLACK, 2.5)
        f.line(q(4, -16), q(4, 16), BLACK, 4)
        f.poly([q(4, -12), q(20, -12), q(20, -30)], closed=False, sw=2.5)
        f.poly([q(4, 12), q(20, 12), q(20, 30)], closed=False, sw=2.5)
    (sx, sy), (gx, gy) = SUPPLY, GROUND
    f.line(at(SUPPLY), at((sx, sy - 9)), BLACK, 2.5)
    f.line(at((sx - 10, sy - 9)), at((sx + 10, sy - 9)), BLACK, 3)
    f.text(at((sx, 0))[0] + 34, at((0, sy - 9))[1] + 5, "supply", 14, "start")
    f.line(at(GROUND), at((gx, gy + 7)), BLACK, 2.5)
    for i, half in enumerate((10, 6, 2)):
        f.line(at((gx - half, gy + 7 + 4 * i)), at((gx + half, gy + 7 + 4 * i)), BLACK, 2.5)
    f.text(at((gx, 0))[0] + 34, at((0, gy + 7))[1] + 5, "ground", 14, "start")
    for w in WIRES:
        f.line(at(w[0]), at(w[1]), BLUE, 4)
    for p in ((80, 100), (120, 100)):
        f.dot(at(p), 6.5, BLUE)
    for p in {p for t in placed for p in t}:
        x, y = at(p)
        f.rect(x - 5, y - 5, 10, 10, RED, RED, 0)
    for label, p, anchor in (("wire 0", (77, 80), "end"), ("wire 1", (58, 96), "middle"),
                             ("wire 2", (124, 92), "start"), ("wire 3", (145, 107), "middle")):
        f.text(*at(p), label, 15, anchor, True, fill=BLUE)
    for label, p, anchor in (("(80, 60)", (77, 59), "end"), ("(80, 140)", (77, 144), "end"),
                             ("(120, 30)", (125, 34), "start"), ("(120, 170)", (125, 168), "start"),
                             ("(40, 100)", (38, 102), "end"), ("(160, 100)", (162, 102), "start"),
                             ("(120, 90)", (125, 83), "start"), ("(120, 110)", (125, 117), "start")):
        f.text(*at(p), label, 13, anchor, mono=True, fill=GREY)
    f.save()


def fig03():
    order = sorted(range(4), key=lambda i: min(p[0] for p in WIRES[i]))
    assert order == [1, 0, 2, 3]
    tests = [(i, j) for n, i in enumerate(order) for j in order[n + 1:]
             if min(p[0] for p in WIRES[j]) <= max(p[0] for p in WIRES[i])]
    assert tests == [(1, 0), (2, 3)] and all(wires_touch(WIRES[i], WIRES[j]) for i, j in tests)
    f = Fig(OUT, "fig03_sweep", 250)
    X = lambda x: 120 + (x - 40) * 3.4  # noqa: E731
    for x in (40, 80, 120, 160):
        f.line((X(x), 24), (X(x), 200), GREY, 1.2, "4 4")
        f.text(X(x), 222, str(x), 14, mono=True)
    f.text(X(160) + 34, 222, "x", 14, bold=True)
    for row, i in enumerate(order):
        y = 44 + row * 42
        lo, hi = min(p[0] for p in WIRES[i]), max(p[0] for p in WIRES[i])
        f.text(100, y + 5, f"wire {i}", 15, "end", True)
        if hi > lo:
            f.line((X(lo), y), (X(hi), y), BLUE, 8)
        else:
            f.dot((X(lo), y), 7, BLUE)
    f.save()


def main() -> None:
    for fn in (fig01, fig02, fig03):
        fn()


if __name__ == "__main__":
    main()
