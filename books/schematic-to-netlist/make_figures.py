# SPDX-License-Identifier: GPL-3.0-or-later
"""Draw the book's figures as SVG. Connections are worked out with the rule in the text."""

from __future__ import annotations

import math
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parent / "common"))

from figures import BLACK, BLUE, GREEN, GREY, LBLUE, LGREY, ORANGE, RED, Fig  # noqa: E402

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
    f = Fig(OUT, "ch02_touch_cases", 440)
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


S = 2.6


def at(p):
    return 300 + (p[0] - 100) * S, 22 + (p[1] - 5) * S


def inverter(f, colours=None):
    """Draw the inverter. `colours` gives a colour for the input, output, supply and ground nets."""
    placed = [[(o[0] + p[0], o[1] + p[1]) for p in PINS] for o in PARTS]
    assert placed[0][1] == SUPPLY and placed[1][2] == GROUND
    assert all(on_wire(t[0], WIRES[0]) for t in placed)
    assert on_wire(placed[0][2], WIRES[2]) and on_wire(placed[1][1], WIRES[2])
    c_in, c_out, c_sup, c_gnd = colours or (BLACK,) * 4
    w_in, w_out = (c_in, c_out) if colours else (BLUE, BLUE)
    for n, (ox, oy) in enumerate(PARTS):
        def q(x, y, ox=ox, oy=oy):
            return at((ox + x, oy + y))

        f.line(q(-20, 0), q(-9 if n == 0 else -2, 0), c_in, 2.5)
        if n == 0:
            f.dot(q(-5.5, 0), 3.5 * S, "#FFFFFF", BLACK, 2.5)
        f.line(q(-2, -14), q(-2, 14), BLACK, 2.5)
        f.line(q(4, -16), q(4, 16), BLACK, 4)
        f.poly([q(4, -12), q(20, -12), q(20, -30)], closed=False, sw=2.5, stroke=(c_sup, c_out)[n])
        f.poly([q(4, 12), q(20, 12), q(20, 30)], closed=False, sw=2.5, stroke=(c_out, c_gnd)[n])
    (sx, sy), (gx, gy) = SUPPLY, GROUND
    f.line(at(SUPPLY), at((sx, sy - 9)), c_sup, 2.5)
    f.line(at((sx - 10, sy - 9)), at((sx + 10, sy - 9)), c_sup, 3)
    f.line(at(GROUND), at((gx, gy + 7)), c_gnd, 2.5)
    for i, half in enumerate((10, 6, 2)):
        f.line(at((gx - half, gy + 7 + 4 * i)), at((gx + half, gy + 7 + 4 * i)), c_gnd, 2.5)
    for n, w in enumerate(WIRES):
        f.line(at(w[0]), at(w[1]), w_in if n < 2 else w_out, 4)
    for p, c in (((80, 100), w_in), ((120, 100), w_out)):
        f.dot(at(p), 6.5, c)
    for p in {p for t in placed for p in t}:
        x, y = at(p)
        c = RED if not colours else c_in if p[0] == 80 else {30: c_sup, 170: c_gnd}.get(p[1], c_out)
        f.rect(x - 5, y - 5, 10, 10, c, c, 0)


def fig02():
    f = Fig(OUT, "ch02_inverter", 530)
    inverter(f)
    f.text(*at((133, 23)), "supply", 14, "start")
    f.text(*at((133, 179)), "ground", 14, "start")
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
    f = Fig(OUT, "ch02_sweep", 250)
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


def ch01_nets():
    f = Fig(OUT, "ch01_inverter_nets", 530)
    inverter(f, (BLUE, GREEN, RED, ORANGE))
    for s, p, anchor, c in (("input", (37, 102), "end", BLUE), ("output", (163, 102), "start", GREEN),
                            ("supply", (133, 23), "start", RED), ("ground", (133, 179), "start", ORANGE)):
        f.text(*at(p), s, 17, anchor, True, fill=c)
    f.text(*at((126, 62)), "MP", 17, "start", True)
    f.text(*at((126, 142)), "MN", 17, "start", True)
    f.save()


def ch01_steps():
    steps = [("The drawing", "wires, parts, labels", None), ("Find what touches", "pairs of things", "Chapter 2"),
             ("Make groups", "these are the nets", "Chapter 3"), ("Give them names", "IN, OUT, net1", "Chapter 4"),
             ("Write each part", "one line of text", "Chapter 5"), ("Write the file", "SPICE, Verilog, VHDL", "Chapters 8 and 9")]
    f = Fig(OUT, "ch01_steps", 560)
    for n, (a, b, ch) in enumerate(steps):
        y = 14 + n * 91
        ends = n == 0
        f.rect(130, y, 270, 60, LBLUE if not ends else LGREY, BLUE if not ends else BLACK, 2.5, 8)
        f.text(265, y + 26, a, 17, bold=True)
        f.text(265, y + 47, b, 14)
        if ch:
            f.text(420, y + 36, ch, 14, "start", fill=GREY)
        if n:
            f.arrow((265, y - 31), (265, y - 1))
    f.save()


class Groups:
    """The structure from chapter 3, step for step."""

    def __init__(self, n):
        self.parent, self.size = list(range(n)), [1] * n

    def find(self, i):
        while self.parent[i] != i:
            self.parent[i] = self.parent[self.parent[i]]
            i = self.parent[i]
        return i

    def join(self, a, b):
        a, b = self.find(a), self.find(b)
        if a == b:
            return
        small, large = (a, b) if self.size[a] < self.size[b] else (b, a)
        self.parent[small] = large
        self.size[large] += self.size[small]


def ball(f, p, n, leader):
    f.dot(p, 19, BLUE if leader else "#FFFFFF", BLUE if leader else BLACK, 2)
    f.text(p[0], p[1] + 6, str(n), 16, bold=True, fill="#FFFFFF" if leader else BLACK)


def ch03_groups():
    # Work the pairs out from the geometry and compare them with the list in the text.
    gates = [(o[0] + p[0], o[1] + p[1]) for o in PARTS for p in PINS]
    things = [*WIRES, *[(p, p) for p in gates], (SUPPLY, SUPPLY), (GROUND, GROUND)]
    pairs = [(0, 1), (2, 3), (4, 0), (7, 0), (6, 2), (8, 2), (5, 10), (9, 11)]
    found = {(i, j) for i in range(12) for j in range(i + 1, 12) if wires_touch(things[i], things[j])}
    assert found == {tuple(sorted(p)) for p in pairs}
    g = Groups(12)
    for a, b in pairs:
        g.join(a, b)
    assert g.parent == [0, 0, 2, 2, 0, 5, 2, 0, 2, 9, 5, 9]
    f = Fig(OUT, "ch03_groups", 210)
    for leader, cx, name in ((0, 100, "input"), (2, 275, "output"), (5, 425, "supply"), (9, 525, "ground")):
        f.text(cx, 24, name, 15, bold=True)
        kids = [i for i, p in enumerate(g.parent) if p == leader and i != leader]
        top = (cx, 64)
        for k, i in enumerate(kids):
            c = (cx + (k - (len(kids) - 1) / 2) * 56, 160)
            d = math.hypot(top[0] - c[0], top[1] - c[1])
            u = ((top[0] - c[0]) / d, (top[1] - c[1]) / d)
            f.arrow((c[0] + u[0] * 20, c[1] + u[1] * 20), (top[0] - u[0] * 22, top[1] - u[1] * 22), sw=2)
            ball(f, c, i, False)
        ball(f, top, leader, True)
    f.save()


def ch03_halving():
    g = Groups(5)
    g.parent = [0, 0, 1, 2, 3]
    assert g.find(4) == 0 and g.parent == [0, 0, 0, 2, 2]
    f = Fig(OUT, "ch03_halving", 330)
    f.panel(8, 100, "Before")
    for i in range(5):
        x = 110 + i * 95
        if i:
            f.arrow((x - 20, 72), (x - 73, 72), sw=2)
        ball(f, (x, 72), i, i == 0)
    f.panel(118, 200, "After")
    where = {0: (300, 150), 1: (210, 215), 2: (390, 215), 3: (330, 285), 4: (450, 285)}
    for i, p in enumerate(g.parent):
        if i != p:
            a, b = where[i], where[p]
            d = math.hypot(b[0] - a[0], b[1] - a[1])
            u = ((b[0] - a[0]) / d, (b[1] - a[1]) / d)
            f.arrow((a[0] + u[0] * 20, a[1] + u[1] * 20), (b[0] - u[0] * 22, b[1] - u[1] * 22), sw=2)
    for i, c in where.items():
        ball(f, c, i, i == 0)
    f.save()


def tag(f, p, name, side):
    """A label: a small flag whose tip is its pin."""
    w = 58 * side
    f.poly([p, (p[0] + 12 * side, p[1] - 13), (p[0] + w, p[1] - 13), (p[0] + w, p[1] + 13), (p[0] + 12 * side, p[1] + 13)],
           LBLUE, BLUE, 2)
    f.text(p[0] + 35 * side, p[1] + 5, name, 14, bold=True, fill=BLUE)


def ch04_label():
    f = Fig(OUT, "ch04_label_joins", 130)
    for box, wire, tip, side in (((20, 35), ((110, 65), (190, 65)), (190, 65), 1), ((490, 35), ((490, 65), (410, 65)), (410, 65), -1)):
        f.rect(*box, 90, 60, "#FFFFFF", BLACK, 2.5)
        f.line(*wire, BLUE, 4)
        tag(f, tip, "CLK", side)
    f.text(65, 70, "clock", 15)
    f.text(535, 70, "counter", 15)
    f.save()


def ch04_two_names():
    extra = [((120, 30), (185, 30)), ((185, 30), (185, 100)), ((185, 100), (160, 100))]
    extra = [((95, 30), (185, 30)), *extra[1:]]
    assert on_wire(SUPPLY, extra[0]) and wires_touch(extra[2], WIRES[3])
    assert not any(wires_touch(extra[0], w) for w in WIRES)
    f = Fig(OUT, "ch04_two_names", 530)
    inverter(f)
    for a, b in extra:
        f.line(at(a), at(b), RED, 4)
    x, y = at(SUPPLY)
    f.rect(x - 5, y - 5, 10, 10, RED, RED, 0)
    f.text(*at((133, 23)), "VDD", 16, "start", True)
    f.line(at((160, 100)), at((160, 112)), BLUE, 2)
    f.text(*at((160, 119)), "OUT", 16, bold=True, fill=BLUE)
    f.text(*at((37, 102)), "IN", 16, "end", True, fill=BLUE)
    f.save()


def ch05_fill():
    template = [("@name", "MP", "the part's name"), ("@D", "OUT", "pin"), ("@G", "IN", "pin"), ("@S", "VDD", "pin"),
                ("@S", "VDD", "pin"), ("pch", "pch", ""), ("w=@w", "w=2u", "the part"), ("l=@l", "l=180n", "the symbol")]
    assert " ".join(v for _, v, _ in template) == "MP OUT IN VDD VDD pch w=2u l=180n"
    f = Fig(OUT, "ch05_fill_template", 250)
    f.text(14, 26, "Template", 15, "start", True)
    f.text(14, 240, "Line", 15, "start", True)
    xs = (50, 120, 178, 236, 298, 360, 435, 530)
    colours = {"the part's name": BLACK, "pin": BLUE, "the part": GREEN, "the symbol": ORANGE, "": GREY}
    for x, (a, b, src) in zip(xs, template):
        f.text(x, 60, a, 17, bold=True, mono=True)
        f.text(x, 206, b, 17, bold=True, mono=True, fill=colours[src])
        f.arrow((x, 72), (x, 186), colours[src], 1.6, 8)
    for x0, x1, s, c in ((12, 88, "name", BLACK), (96, 322, "nets on the pins", BLUE), (394, 476, "part", GREEN), (484, 576, "default", ORANGE)):
        f.rect(x0, 108, x1 - x0, 34, "#FFFFFF", c, 2, 6)
        f.text((x0 + x1) / 2, 130, s, 14, bold=True, fill=c)
    f.save()


def main() -> None:
    for fn in (ch01_nets, ch01_steps, fig01, fig02, fig03, ch03_groups, ch03_halving, ch04_label, ch04_two_names, ch05_fill):
        fn()


if __name__ == "__main__":
    main()
