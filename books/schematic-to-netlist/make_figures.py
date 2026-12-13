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


def triangle(f, x, y, w=60, h=56, colour=BLACK):
    """An inverter symbol. Returns the positions of its input and its output."""
    f.poly([(x, y - h / 2), (x, y + h / 2), (x + w, y)], "#FFFFFF", colour, 2.5)
    f.dot((x + w + 6, y), 6, "#FFFFFF", colour, 2.5)
    return (x, y), (x + w + 12, y)


def ch06_bits():
    f = Fig(OUT, "ch06_bits", 300)
    f.panel(8, 100, "On the drawing")
    f.line((60, 70), (330, 70), BLUE, 9)
    f.text(195, 56, "D[3:0]", 16, bold=True, fill=BLUE)
    f.line((420, 70), (540, 70), BLUE, 3)
    f.text(480, 56, "D[2]", 16, bold=True, fill=BLUE)
    f.panel(118, 172, "In the circuit")
    for i, bit in enumerate((3, 2, 1, 0)):
        y = 162 + i * 34
        c = GREEN if bit == 2 else BLUE
        f.line((120, y), (330, y), c, 3)
        f.text(106, y + 5, f"D[{bit}]", 15, "end", bit == 2, True, c)
        if bit == 2:
            f.line((330, y), (420, y), GREEN, 2, "5 5")
            f.line((420, y), (540, y), GREEN, 3)
            f.text(480, y - 10, "D[2]", 15, bold=True, mono=True, fill=GREEN)
    f.save()


def ch06_tap():
    f = Fig(OUT, "ch06_tap", 210)
    f.line((60, 40), (540, 40), BLUE, 9)
    f.text(110, 72, "D[3:0]", 16, bold=True, fill=BLUE)
    f.line((300, 44), (320, 84), BLACK, 3)
    f.text(292, 76, "tap", 15, "end")
    f.line((320, 84), (320, 160), BLUE, 3)
    f.line((320, 160), (420, 160), BLUE, 3)
    f.text(334, 128, "D[2]", 16, "start", True, fill=BLUE)
    f.rect(420, 130, 110, 60, "#FFFFFF", BLACK, 2.5)
    f.text(475, 165, "a part", 15)
    f.save()


def ch06_array():
    f = Fig(OUT, "ch06_array", 420)
    f.panel(8, 112, "Drawn")
    a, b = triangle(f, 270, 72)
    f.line((120, 72), a, BLUE, 8)
    f.line(b, (480, 72), BLUE, 8)
    f.text(180, 56, "D[3:0]", 16, bold=True, fill=BLUE)
    f.text(420, 56, "N[3:0]", 16, bold=True, fill=BLUE)
    f.text(360, 108, "X1[3:0]", 15, "start", True)
    f.panel(130, 282, "Meant")
    for i, bit in enumerate((3, 2, 1, 0)):
        y = 182 + i * 62
        a, b = triangle(f, 275, y, 46, 42)
        f.line((170, y), a, BLUE, 3)
        f.line(b, (430, y), BLUE, 3)
        f.text(158, y + 5, f"D[{bit}]", 15, "end", mono=True, fill=BLUE)
        f.text(442, y + 5, f"N[{bit}]", 15, "start", mono=True, fill=BLUE)
        f.text(352, y + 24, f"X1[{bit}]", 14, "start", True)
    f.save()


def ch07_block():
    f = Fig(OUT, "ch07_block", 290)
    f.rect(12, 8, 210, 272, "#FFFFFF", BLACK, 2, 8)
    f.text(26, 33, "The symbol", 16, "start", True)
    a, b = triangle(f, 84, 150)
    f.line((50, 150), a, BLACK, 2.5)
    f.line(b, (186, 150), BLACK, 2.5)
    for x, n in ((50, "IN"), (186, "OUT")):
        f.rect(x - 5, 145, 10, 10, RED, RED, 0)
        f.text(x, 136, n, 15, bold=True)
    f.rect(242, 8, 346, 272, "#FFFFFF", BLACK, 2, 8)
    f.text(256, 33, "The sheet", 16, "start", True)
    # The inverter at a smaller scale.
    s = 1.35
    q = lambda p: (410 + (p[0] - 100) * s, 150 + (p[1] - 100) * s)  # noqa: E731
    for n, (ox, oy) in enumerate(PARTS):
        g = lambda x, y, ox=ox, oy=oy: q((ox + x, oy + y))  # noqa: E731
        f.line(g(-20, 0), g(-9 if n == 0 else -2, 0), BLACK, 2)
        if n == 0:
            f.dot(g(-5.5, 0), 3.5 * s, "#FFFFFF", BLACK, 2)
        f.line(g(-2, -14), g(-2, 14), BLACK, 2)
        f.line(g(4, -16), g(4, 16), BLACK, 3)
        f.poly([g(4, -12), g(20, -12), g(20, -30)], closed=False, sw=2)
        f.poly([g(4, 12), g(20, 12), g(20, 30)], closed=False, sw=2)
    f.line(q((110, 30)), q((130, 30)), BLACK, 2.5)
    f.text(q((133, 30))[0], q((0, 30))[1] + 5, "VDD", 14, "start", True)
    for i, half in enumerate((10, 6, 2)):
        f.line(q((120 - half, 170 + 4 * i)), q((120 + half, 170 + 4 * i)), BLACK, 2)
    for w in WIRES:
        f.line(q(w[0]), q(w[1]), BLUE, 3)
    for p in ((80, 100), (120, 100)):
        f.dot(q(p), 4.5, BLUE)
    tag(f, q(WIRES[1][0]), "IN", -1)
    tag(f, q(WIRES[3][1]), "OUT", 1)
    f.save()


def ch07_tree():
    uses = {"top": ["buf"] * 3, "buf": ["inv"] * 2, "inv": []}

    def count(s):
        return 1 + sum(count(c) for c in uses[s])

    assert count("top") == 10 and len(uses) == 3
    f = Fig(OUT, "ch07_tree", 240)

    def box(x, y, s):
        f.rect(x - 34, y, 68, 36, LBLUE, BLUE, 2, 6)
        f.text(x, y + 24, s, 16, bold=True)

    for i in range(3):
        x = 110 + i * 190
        f.line((300, 50), (x, 100), GREY, 2)
        for d in (-45, 45):
            f.line((x, 136), (x + d, 186), GREY, 2)
            box(x + d, 186, "inv")
        box(x, 100, "buf")
    box(300, 14, "top")
    f.save()


def ch08_ring():
    f = Fig(OUT, "ch08_ring", 190)
    y = 70
    xs = (110, 270, 430)
    ends = [triangle(f, x, y) for x in xs]
    for i, n in enumerate(("X1", "X2", "X3")):
        f.text(xs[i] + 22, y + 46, n, 15, bold=True)
    f.line(ends[0][1], ends[1][0], BLUE, 3.5)
    f.line(ends[1][1], ends[2][0], BLUE, 3.5)
    f.poly([ends[2][1], (550, y), (550, 155), (50, 155), (50, y), ends[0][0]], closed=False, stroke=BLUE, sw=3.5)
    for x, n in ((80, "A"), (226, "B"), (386, "C")):
        f.text(x, y - 12, n, 18, bold=True, fill=BLUE)
    f.save()


def ch08_wave():
    rows = [line.split(",") for line in (ROOT / "data" / "ring.csv").read_text().splitlines()[2:]]
    data = [[float(v) for v in r] for r in rows]
    f = Fig(OUT, "ch08_wave", 400)
    X = lambda t: 70 + (t - 400) * 1.25  # noqa: E731
    for k, (name, c) in enumerate((("A", BLUE), ("B", GREEN), ("C", ORANGE))):
        top = 20 + k * 112
        Y = lambda v, top=top: top + 84 * (1 - v / 1.8)  # noqa: E731
        for v, s in ((0, "0 V"), (1.8, "1.8 V")):
            f.line((X(400), Y(v)), (X(800), Y(v)), "#BBBBBB", 1)
            f.text(62, Y(v) + 5, s, 13, "end")
        f.poly([(X(r[0]), Y(r[k + 1])) for r in data], closed=False, stroke=c, sw=2.5)
        f.text(584, top + 48, name, 18, bold=True, fill=c)
    for t in range(400, 801, 100):
        f.line((X(t), 20), (X(t), 336), "#BBBBBB", 1, "3 4")
        f.text(X(t), 360, f"{t / 1000:.1f}", 14)
    f.text(X(600), 386, "time in nanoseconds", 14)
    f.save()


def ch09_buf4():
    f = Fig(OUT, "ch09_buf4", 140)
    a, b = triangle(f, 170, 66)
    c, d = triangle(f, 360, 66)
    for p, q, n in (((50, 66), a, "D[3:0]"), (b, c, "N[3:0]"), (d, (550, 66), "Q[3:0]")):
        f.line(p, q, BLUE, 8)
        f.text((p[0] + q[0]) / 2, 46, n, 16, bold=True, fill=BLUE)
    f.text(206, 118, "X1[3:0]", 15, bold=True)
    f.text(396, 118, "X2[3:0]", 15, bold=True)
    f.save()


def ch10_drivers():
    f = Fig(OUT, "ch10_drivers", 420)
    cases = (("One output, two inputs", "oii", True), ("Two outputs", "ooi", False), ("Only inputs", "iii", False))
    for n, (title, pins, fine) in enumerate(cases):
        y = 8 + n * 137
        f.panel(y, 127, title, GREEN if fine else RED)
        mid = y + 78
        f.line((150, mid), (450, mid), BLUE, 4)
        for (x, side), kind in zip(((150, -1), (450, 1), (300, 0)), pins):
            if side == 0:
                f.line((300, mid), (300, mid - 26), BLUE, 4)
                f.dot((300, mid), 6, BLUE)
                f.rect(262, mid - 58, 76, 32, LGREY if kind == "i" else LBLUE, BLACK if kind == "i" else BLUE, 2, 4)
                f.text(300, mid - 37, "output" if kind == "o" else "input", 14, bold=kind == "o")
            else:
                x0 = x - 90 if side < 0 else x
                f.rect(x0, mid - 18, 90, 36, LGREY if kind == "i" else LBLUE, BLACK if kind == "i" else BLUE, 2, 4)
                f.text(x0 + 45, mid + 5, "output" if kind == "o" else "input", 14, bold=kind == "o")
    f.save()


def ch10_near():
    up, across = ((60, 20), (60, 59.8)), ((10, 60), (110, 60))
    gap = distance(up[1], across)
    assert not wires_touch(up, across) and abs(gap - 0.2) < 1e-9
    f = Fig(OUT, "ch10_near_miss", 250)
    f.rect(12, 8, 280, 234, "#FFFFFF", BLACK, 2, 8)
    f.text(26, 33, "As you see it", 16, "start", True)
    s, o = 2.2, (20, 60)
    for a, b in (up, across):
        f.line((o[0] + a[0] * s, o[1] + a[1] * s), (o[0] + b[0] * s, o[1] + b[1] * s), BLUE, 4)
    f.dot((o[0] + 60 * s, o[1] + 60 * s), 20, "none", RED, 2)
    f.rect(308, 8, 280, 234, "#FFFFFF", BLACK, 2, 8)
    f.text(322, 33, "Forty times larger", 16, "start", True)
    z = s * 40
    cy = 192 - gap * z
    f.line((448, 50), (448, cy), BLUE, 4, cap="butt")
    f.line((330, 192), (566, 192), BLUE, 4)
    f.line((470, cy), (470, 192), RED, 2)
    for y in (cy, 192):
        f.line((464, y), (476, y), RED, 2)
    f.text(484, (cy + 192) / 2 + 5, "0.2 units", 14, "start", True, fill=RED)
    f.save()


# Layer, left, top, right, bottom. The diffusion is already cut under the gate.
LAYOUT = [
    ("metal", 0, -24, 100, -10), ("metal", 22, -14, 34, 26), ("contact", 25, 17, 31, 23),
    ("metal", 0, 86, 100, 100), ("metal", 22, 60, 34, 90), ("contact", 25, 62, 31, 68),
    ("metal", 66, 14, 78, 72), ("contact", 69, 17, 75, 23), ("contact", 69, 62, 75, 68), ("metal", 72, 36, 100, 48),
    ("poly", 46, 2, 54, 78), ("poly", 34, 37, 50, 49), ("contact", 37, 40, 43, 46), ("metal", 0, 37, 46, 49),
    ("diffusion", 20, 10, 46, 30), ("diffusion", 54, 10, 80, 30),
    ("diffusion", 20, 60, 46, 70), ("diffusion", 54, 60, 80, 70),
]


def joined(a, b):
    touch = a[1] <= b[3] and b[1] <= a[3] and a[2] <= b[4] and b[2] <= a[4]
    return touch and (a[0] == b[0] or "contact" in (a[0], b[0]))


def layout_groups(shapes):
    g = Groups(len(shapes))
    for i in range(len(shapes)):
        for j in range(i + 1, len(shapes)):
            if joined(shapes[i], shapes[j]):
                g.join(i, j)
    return {i: g.find(i) for i in range(len(shapes))}


def ch11_layout():
    net = layout_groups(LAYOUT)
    assert len(set(net.values())) == 4
    # Supply, ground, output and input by the shapes that must be on them.
    sup, gnd, out, inp = net[0], net[3], net[6], net[10]
    assert len({sup, gnd, out, inp}) == 4
    assert [net[i] for i in (14, 15, 16, 17)] == [sup, out, gnd, out] and net[13] == inp
    f = Fig(OUT, "ch11_layout", 520)
    s = 3.6
    X, Y = (lambda x: 60 + x * s), (lambda y: 100 + y * s)
    fills = {"diffusion": "#9BD6A6", "poly": "#E58A8A", "contact": "#222222"}
    for layer in ("diffusion", "poly"):
        for l, x0, y0, x1, y1 in LAYOUT:
            if l == layer:
                f.rect(X(x0), Y(y0), (x1 - x0) * s, (y1 - y0) * s, fills[l], "none", 0)
    f.rect(X(46), Y(10), 8 * s, 20 * s, "#C45C5C", "none", 0)
    f.rect(X(46), Y(60), 8 * s, 10 * s, "#C45C5C", "none", 0)
    for l, x0, y0, x1, y1 in LAYOUT:
        if l == "metal":
            f.poly([(X(x0), Y(y0)), (X(x1), Y(y0)), (X(x1), Y(y1)), (X(x0), Y(y1))], "#7FA8DC", "#7FA8DC", 0, opacity=0.6)
    for l, x0, y0, x1, y1 in LAYOUT:
        if l == "contact":
            f.rect(X(x0), Y(y0), (x1 - x0) * s, (y1 - y0) * s, fills[l], "none", 0)
    f.text(X(50), Y(-15), "supply", 15, bold=True)
    f.text(X(50), Y(95), "ground", 15, bold=True)
    f.text(X(15), Y(44.5), "input", 15, bold=True)
    f.text(X(90), Y(43.5), "output", 15, bold=True)
    for i, (c, n) in enumerate((("#9BD6A6", "diffusion"), ("#E58A8A", "poly"), ("#B2CAEA", "metal"), ("#222222", "contact"))):
        f.rect(462, 110 + i * 34, 20, 20, c, BLACK, 1)
        f.text(492, 125 + i * 34, n, 15, "start")
    f.save()


def ch11_colours():
    devices = [("pch", [("ds", 1), ("gate", 0), ("ds", 2), ("body", 2)]), ("nch", [("ds", 1), ("gate", 0), ("ds", 3), ("body", 3)])]
    net = [0] * 4
    dev = [(k, tuple(sorted((r, net[n]) for r, n in p))) for k, p in devices]
    seen = [tuple(sorted((r, dev[d]) for d, (_, p) in enumerate(devices) for r, n in p if n == i)) for i in range(4)]
    assert len(set(seen)) == 4
    f = Fig(OUT, "ch11_colours", 290)
    why = ("on two gates", "on both transistors", "only on pch", "only on nch")
    f.text(130, 26, "At the start", 16, bold=True)
    f.text(400, 26, "After one round", 16, bold=True)
    for i, (n, c) in enumerate(zip(("IN", "OUT", "VDD", "0"), (BLUE, GREEN, RED, ORANGE))):
        y = 66 + i * 60
        f.dot((130, y), 20, "#CCCCCC", BLACK, 2)
        f.text(130, y + 5, n, 13, bold=True)
        f.arrow((160, y), (280, y), GREY, 2)
        f.dot((310, y), 20, c, BLACK, 2)
        f.text(310, y + 5, n, 13, bold=True, fill="#FFFFFF")
        f.text(346, y + 5, why[i], 15, "start")
    f.save()


def ch11_rings():
    f = Fig(OUT, "ch11_rings", 290)

    def ring(cx, cy, r, n):
        pts = [(cx + r * math.cos(-math.pi / 2 + 2 * math.pi * i / n), cy + r * math.sin(-math.pi / 2 + 2 * math.pi * i / n)) for i in range(n)]
        for i, p in enumerate(pts):
            q = pts[(i + 1) % n]
            d = math.hypot(q[0] - p[0], q[1] - p[1])
            u = ((q[0] - p[0]) / d, (q[1] - p[1]) / d)
            f.arrow((p[0] + u[0] * 19, p[1] + u[1] * 19), (q[0] - u[0] * 20, q[1] - u[1] * 20), BLUE, 2.5)
        for p in pts:
            f.dot(p, 17, LBLUE, BLUE, 2)
            f.text(p[0], p[1] + 5, "inv", 13, bold=True)

    ring(150, 150, 100, 6)
    ring(365, 165, 52, 3)
    ring(515, 165, 52, 3)
    f.save()


def cover(author):
    """The cover, 1264 by 1680. Reuses the geometry of the inverter."""
    W, H = 1264, 1680
    f = Fig(OUT, "cover", H)
    # Charcoal, cream and rust orange, after Gruvbox (MIT).
    ink, rust, dim = "#FBF1C7", "#FE8019", "#A89984"
    blue, green, red, amber = "#83A598", "#B8BB26", "#FB4934", "#FABD2F"
    f.rect(0, 0, W, H, "#1D2021", "none", 0)
    for i in range(0, W, 42):
        f.line((i, 0), (i, H), "#282828", 1)
    for i in range(0, H, 42):
        f.line((0, i), (W, i), "#282828", 1)
    f.rect(84, 92, 1096, 8, rust, "none", 0, 4)
    f.text(84, 250, "From Schematic", 104, "start", True, fill=ink)
    f.text(84, 366, "to Netlist", 104, "start", True, fill=rust)
    f.text(84, 446, "How a program turns a drawing", 36, "start", fill="#D5C4A1")
    f.text(84, 494, "into a circuit", 36, "start", fill="#D5C4A1")
    f.rect(84, 580, 1096, 560, "#17191A", "#665C54", 2, 24)
    s = 3.1
    at_ = lambda p: (560 + (p[0] - 100) * s, 860 + (p[1] - 100) * s)  # noqa: E731
    for n, (ox, oy) in enumerate(PARTS):
        q = lambda x, y, ox=ox, oy=oy: at_((ox + x, oy + y))  # noqa: E731
        f.line(q(-20, 0), q(-9 if n == 0 else -2, 0), blue, 4)
        if n == 0:
            f.dot(q(-5.5, 0), 3.5 * s, "#17191A", ink, 4)
        f.line(q(-2, -14), q(-2, 14), ink, 4)
        f.line(q(4, -16), q(4, 16), ink, 6)
        f.poly([q(4, -12), q(20, -12), q(20, -30)], closed=False, sw=4, stroke=(red, green)[n])
        f.poly([q(4, 12), q(20, 12), q(20, 30)], closed=False, sw=4, stroke=(green, amber)[n])
    f.line(at_((108, 30)), at_((132, 30)), red, 5)
    for i, half in enumerate((12, 7, 2)):
        f.line(at_((120 - half, 170 + 4 * i)), at_((120 + half, 170 + 4 * i)), amber, 4)
    for n, w in enumerate(WIRES):
        f.line(at_(w[0]), at_(w[1]), blue if n < 2 else green, 7)
    for p, c in (((80, 100), blue), ((120, 100), green)):
        f.dot(at_(p), 11, c)
    for s_, p, a, c in (("IN", (36, 103), "end", blue), ("OUT", (164, 103), "start", green), ("VDD", (136, 33), "start", red), ("0", (136, 178), "start", amber)):
        f.text(*at_(p), s_, 34, a, True, True, c)
    f.rect(84, 1190, 1096, 200, "#32302F", "#665C54", 2, 20)
    for row, line in enumerate(((("MP", ink), ("OUT", green), ("IN", blue), ("VDD", red), ("VDD", red), ("pch", dim), ("w=2u", dim)),
                                (("MN", ink), ("OUT", green), ("IN", blue), ("0", amber), ("0", amber), ("nch", dim), ("w=1u", dim)))):
        for (word, c), x in zip(line, (140, 250, 390, 500, 640, 800, 940)):
            f.text(x, 1272 + row * 68, word, 42, "start", True, True, c)
    f.text(84, 1580, author, 44, "start", True, fill=ink)
    svg = "\n".join(f.parts)
    (ROOT / "cover.svg").write_text(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}">\n{svg}\n</svg>\n', encoding="utf-8")


def main() -> None:
    for fn in (ch01_nets, ch01_steps, fig01, fig02, fig03, ch03_groups, ch03_halving, ch04_label, ch04_two_names, ch05_fill,
               ch06_bits, ch06_tap, ch06_array, ch07_block, ch07_tree, ch08_ring, ch08_wave, ch09_buf4,
               ch10_drivers, ch10_near, ch11_layout, ch11_colours, ch11_rings):
        fn()


if __name__ == "__main__":
    main()
