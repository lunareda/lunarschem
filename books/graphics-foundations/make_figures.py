#!/usr/bin/env python3
"""Draw the book's figures as SVG. Geometry is computed with the formulas in the text."""

from __future__ import annotations

import math
from html import escape
from pathlib import Path

OUT = Path(__file__).resolve().parent / "images"
BLUE, GREEN, RED, ORANGE, GREY, BLACK = "#0066CC", "#007A3D", "#CC1A1A", "#C86400", "#777777", "#000000"
LBLUE, LGREEN, LGREY = "#EEF6FF", "#EEFBF3", "#EEEEEE"


class Fig:
    def __init__(self, name: str, height: int) -> None:
        self.name, self.h, self.parts = name, height, []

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
        (OUT / f"{self.name}.svg").write_text(
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 600 {self.h}">\n'
            f'<rect x="0" y="0" width="600" height="{self.h}" fill="#FFFFFF" stroke="none"/>\n' + "\n".join(self.parts) + "\n</svg>\n",
            encoding="utf-8")


# The formulas of chapters 4 and 5.
def place(p, origin=(0, 0), turns=0, flip=False):
    x, y = (-p[0] if flip else p[0]), p[1]
    x, y = [(x, y), (-y, x), (-x, -y), (y, -x)][turns % 4]
    return origin[0] + x, origin[1] + y


def compose(parent, child):
    (po, pt, pf), (co, ct, cf) = parent, child
    return place(co, po, pt, pf), (pt + (-ct if pf else ct)) % 4, pf != cf


def on_arc(c, r, deg):
    a = math.radians(deg)
    return c[0] + r * math.cos(a), c[1] - r * math.sin(a)


def arc_pts(c, r, start, sweep, n=72):
    return [on_arc(c, r, start + sweep * i / n) for i in range(n + 1)]


def seg_dist(p, a, b):
    dx, dy = b[0] - a[0], b[1] - a[1]
    t = ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy)
    c = min(1.0, max(0.0, t))
    q = (a[0] + c * dx, a[1] + c * dy)
    return math.hypot(p[0] - q[0], p[1] - q[1]), t, q


def coverage(x, y, a, b, half, n=16):
    """Share of the unit pixel at (x, y) inside a round-capped stroke."""
    hit = sum(seg_dist((x + (i + .5) / n, y + (j + .5) / n), a, b)[0] <= half for i in range(n) for j in range(n))
    return hit / (n * n)


def mix(c, over=(0, 102, 204), under=(255, 255, 255)):
    return "#%02X%02X%02X" % tuple(round(c * s + (1 - c) * d) for s, d in zip(over, under))


def pixels(f, x0, y0, cols, rows, size, a, b, half, numbers=True):
    for r in range(rows):
        for c in range(cols):
            v = coverage(c, r, a, b, half)
            f.rect(x0 + c * size, y0 + r * size, size, size, mix(v), "#BBBBBB", 1)
            if numbers and v > 0.004:
                f.text(x0 + (c + .5) * size, y0 + (r + .5) * size + 4, f"{round(v * 100)}", 12, fill="#FFFFFF" if v > .5 else BLACK)


def fig01():
    f = Fig("fig01_vector_vs_raster", 560)
    f.panel(8, 200, "The description")
    X, Y = lambda x: 90 + x * 4.4, lambda y: 20 + y * 1.9
    f.line((X(10), Y(80)), (X(90), Y(30)), BLUE, 6)
    f.dot((X(10), Y(80)), 5, RED); f.dot((X(90), Y(30)), 5, RED)
    f.text(X(10) - 8, Y(80) - 14, "A (10, 80)", 15, mono=True); f.text(X(90) - 6, Y(30) - 14, "B (90, 30)", 15, mono=True)
    f.panel(220, 330, "The pixels, with the percentage of each one covered")
    pixels(f, 34, 262, 14, 7, 38, (1.2, 6.1), (12.8, .9), .75)
    f.save()


def fig02():
    f = Fig("fig02_render_pipeline", 400)
    f.rect(110, 14, 380, 74, LBLUE, BLUE, 2.5, 8)
    f.text(300, 44, "Schematic", 18, bold=True); f.text(300, 70, "wires, symbols, properties")
    f.arrow((300, 88), (300, 128))
    f.rect(60, 128, 480, 104, LGREEN, GREEN, 2.5, 8)
    f.text(300, 158, "Scene", 18, bold=True)
    f.text(300, 184, "a flat list of lines, arcs, polygons and text")
    f.text(300, 208, "positions, labels and colours already worked out")
    for x, t, u in ((110, "SVG", "a text file"), (300, "PNG", "pixels, no window"), (490, "Screen", "the live canvas")):
        f.arrow((x, 232), (x, 290)); f.rect(x - 85, 290, 170, 80, LGREY, "#444444", 2, 8)
        f.text(x, 322, t, 17, bold=True); f.text(x, 348, u)
    f.save()


def fig03():
    f = Fig("fig03_coord_spaces", 700)
    body = [(-30, 0), (-20, 0), (-20, -8), (20, -8), (20, 8), (-20, 8), (-20, 0)]
    pin, inst = (30, 0), ((200, 140), 1, False)
    w = place(pin, *inst); off, z = (-150, -100), 2
    s = (off[0] + w[0] * z, off[1] + w[1] * z)
    assert w == (200, 170) and s == (250, 240)
    f.panel(8, 180, "Symbol space")
    L = lambda p: (300 + p[0] * 3, 112 + p[1] * 3)
    f.line((180, 112), (430, 112), GREY, 1.5, "5 5"); f.line((300, 50), (300, 176), GREY, 1.5, "5 5")
    f.poly([L(p) for p in body], "none", BLUE, 4, False); f.line(L((20, 0)), L(pin), BLUE, 4)
    f.dot(L(pin), 7, RED); f.text(405, 100, "pin (30, 0)", 15, "start", mono=True); f.text(290, 170, "(0, 0)", 14, "end", mono=True)
    f.arrow((300, 190), (300, 226)); f.text(316, 213, "turn by 90°, move to (200, 140)", 15, "start")
    f.panel(228, 212, "World space")
    W = lambda p: (60 + p[0], 250 + p[1])
    f.arrow(W((0, 20)), W((440, 20)), GREY, 1.5); f.arrow(W((0, 20)), W((0, 180)), GREY, 1.5)
    f.text(510, 275, "+x", 14, mono=True); f.text(46, 430, "+y", 14, mono=True)
    f.poly([W(place(p, *inst)) for p in body], "none", BLUE, 3, False); f.line(W(place((20, 0), *inst)), W(w), BLUE, 3)
    f.dot(W(w), 6, RED); f.text(W(w)[0] + 16, W(w)[1] + 6, "pin (200, 170)", 15, "start", mono=True)
    f.arrow((300, 442), (300, 478)); f.text(316, 465, "camera: offset (−150, −100), zoom 2", 15, "start")
    f.panel(480, 212, "Screen space")
    S = lambda p: (130 + p[0] * .55, 514 + p[1] * .55)
    f.rect(130, 514, 352, 165, LBLUE, BLACK, 2)
    C = lambda p: S((off[0] + p[0] * z, off[1] + p[1] * z))
    f.poly([C(place(p, *inst)) for p in body], "none", BLUE, 4, False); f.line(C(place((20, 0), *inst)), C(w), BLUE, 4)
    f.dot(C(w), 7, RED); f.text(C(w)[0] + 16, C(w)[1] + 6, "pin (250, 240)", 15, "start", mono=True)
    f.text(124, 528, "(0, 0)", 14, "end", mono=True); f.text(476, 672, "640 × 300 window", 13, "end")
    f.save()


def fig04():
    f = Fig("fig04_bbox_sentinel_bug", 560)
    k = .26
    for y, title, box, col in ((8, "Starting from (0, 0, 0, 0)", (0, 0, 1000, 700), RED), (288, "Starting from nothing", (800, 500, 1000, 700), GREEN)):
        f.panel(y, 264, title)
        M = lambda p: (150 + p[0] * k, y + 50 + p[1] * k)
        f.dot(M((0, 0)), 5); f.text(142, y + 55, "(0, 0)", 14, "end", mono=True)
        a, b = M((800, 500)), M((1000, 700))
        f.rect(a[0], a[1], b[0] - a[0], b[1] - a[1], LBLUE, BLUE, 3); f.text((a[0] + b[0]) / 2, (a[1] + b[1]) / 2 + 5, "circuit", 13)
        p, q = M(box[:2]), M(box[2:]); g = 4
        f.rect(p[0] - g, p[1] - g, q[0] - p[0] + 2 * g, q[1] - p[1] + 2 * g, "none", col, 2.5, 0, "7 5")
        w, h = box[2] - box[0], box[3] - box[1]
        f.text(435, y + 130, f"box: {w} × {h}", 15, "start", True, fill=col)
    f.save()


def fig08():
    f = Fig("fig08_basis_vectors", 330)
    for x0, title, t in ((12, "Before", 0), (306, "After a quarter turn", 1)):
        f.panel(8, 314, title, x=x0, w=282)
        o, k = (x0 + 141, 178), 74
        P = lambda p: (o[0] + p[0] * k, o[1] + p[1] * k)
        f.line(P((-1.7, 0)), P((1.7, 0)), GREY, 1.2, "4 5"); f.line(P((0, -1.5)), P((0, 1.7)), GREY, 1.2, "4 5")
        i, j, p = place((1, 0), turns=t), place((0, 1), turns=t), place((1, 1), turns=t)
        f.line(P(i), P(p), GREY, 1.5, "5 4"); f.line(P(j), P(p), GREY, 1.5, "5 4")
        f.arrow(o, P(i), RED, 4, 14); f.arrow(o, P(j), GREEN, 4, 14); f.dot(P(p), 7, BLUE)
        fmt = lambda v: f"({v[0]}, {v[1]})".replace("-", "−")
        for v, c, n in ((i, RED, "x"), (j, GREEN, "y"), (p, BLUE, "P")):
            q = P(v); dx = 0 if v[0] == 0 else (4 if v[0] > 0 else -8)
            f.text(q[0] + dx, q[1] + (22 if v[1] > 0 else -12), f"{n} {fmt(v)}", 14, bold=True, fill=c)
    f.save()


def fig09():
    f = Fig("fig09_flip_and_rotate", 470)
    flag = [(0, 0), (0, -2), (2, -1.5), (0, -1)]  # an asymmetric flag on a pole
    tip = (2, -1.5)
    steps = {"Flip, then turn": [lambda p: p, lambda p: place(p, flip=True), lambda p: place(p, turns=1, flip=True)],
             "Turn, then flip": [lambda p: p, lambda p: place(p, turns=1), lambda p: place(place(p, turns=1), flip=True)]}
    for row, (title, fs) in enumerate(steps.items()):
        y = 8 + row * 230
        f.panel(y, 222, title, GREEN if row == 0 else RED)
        for c, fn in enumerate(fs):
            o, k = (110 + c * 190, y + 118), 30
            P = lambda p: (o[0] + p[0] * k, o[1] + p[1] * k)
            f.line(P((-2.4, 0)), P((2.4, 0)), GREY, 1.2, "4 5"); f.line(P((0, -2.4)), P((0, 2.4)), GREY, 1.2, "4 5")
            q = [P(fn(p)) for p in flag]
            f.poly(q[1:], LBLUE, BLUE, 3); f.line(q[0], q[1], BLUE, 4); f.dot(q[2], 5, RED); f.dot(o, 4)
            t = fn(tip); f.text(o[0], y + 210, f"({t[0]:g}, {t[1]:g})".replace("-", "−"), 15, mono=True)
            if c < 2:
                f.arrow((o[0] + 80, y + 118), (o[0] + 108, y + 118))
    f.save()


def fig10():
    f = Fig("fig10_arc_cardinal_bbox", 280)
    for x0, title, col in ((12, "Ends only", RED), (306, "Ends and the top", GREEN)):
        f.panel(8, 264, title, x=x0, w=282)
        c, r = (x0 + 141, 208), 120
        pts = arc_pts(c, r, 45, 90)
        f.dot(c, 4, GREY); f.poly([c, pts[0]], "none", GREY, 1.2, False, "4 5"); f.poly([c, pts[-1]], "none", GREY, 1.2, False, "4 5")
        top = min(p[1] for p in pts) if col == GREEN else pts[0][1]
        bot = pts[0][1]
        f.rect(pts[-1][0], top, pts[0][0] - pts[-1][0], max(bot - top, 1), "none", col, 2.5, 0, "6 4")
        f.poly(pts, "none", BLUE, 5, False)
        f.dot(pts[0], 6, BLACK); f.dot(pts[-1], 6, BLACK)
        f.text(pts[0][0] + 10, pts[0][1] + 20, "45°", 14, "start"); f.text(pts[-1][0] - 10, pts[-1][1] + 20, "135°", 14, "end")
        if col == GREEN:
            f.dot(on_arc(c, r, 90), 6, GREEN); f.text(c[0], c[1] - r - 12, "90°", 14)
    f.save()


def fig11():
    f = Fig("fig11_point_to_segment", 300)
    a, b = (170, 210), (430, 150)
    f.line(a, b, BLUE, 7)
    f.text(a[0] - 6, a[1] + 28, "A, t = 0", 15); f.text(b[0] + 8, b[1] + 28, "B, t = 1", 15)
    for p in ((100, 130), (300, 70), (530, 60)):
        d, t, q = seg_dist(p, a, b)
        f.line(p, q, RED, 2.5, "6 5"); f.dot(p, 7, RED); f.dot(q, 5)
        f.text(p[0], p[1] - 16, f"t = {t:.2f}".replace("-", "−"), 15, bold=True)
    f.text(300, 282, "Dashed: the shortest way from each click to the wire", 14)
    f.save()


def fig11b():
    f = Fig("fig11b_arc_tessellation", 520)
    f.panel(8, 246, "Chords")
    c, r, step = (300, 400), 310, 40
    chord = [on_arc(c, r, 90 + step * s) for s in (.5, -.5)]
    f.poly(arc_pts(c, r, 130, -80), "none", BLUE, 3, False)
    f.poly([on_arc(c, r, 130), chord[0], chord[1], on_arc(c, r, 50)], "none", RED, 3, False)
    f.dot(chord[0], 6); f.dot(chord[1], 6)
    mid = ((chord[0][0] + chord[1][0]) / 2, chord[0][1])
    f.line(on_arc(c, r, 90), mid, GREEN, 4); f.text(314, (c[1] - r + mid[1]) / 2 + 6, "e", 18, "start", True, fill=GREEN)
    f.text(300, 240, "e = r · (1 − cos(step / 2))", 16, mono=True)
    f.panel(266, 246, "One cubic curve for a quarter circle")
    c, r = (130, 480), 170
    k = 4 / 3 * math.tan(math.radians(90) / 4)
    p = [(c[0] + r, c[1]), (c[0] + r, c[1] - k * r), (c[0] + k * r, c[1] - r), (c[0], c[1] - r)]
    bez = [tuple((1 - t) ** 3 * p[0][i] + 3 * (1 - t) ** 2 * t * p[1][i] + 3 * (1 - t) * t * t * p[2][i] + t ** 3 * p[3][i] for i in (0, 1)) for t in [n / 60 for n in range(61)]]
    f.line(p[0], p[1], GREY, 1.8, "5 4"); f.line(p[3], p[2], GREY, 1.8, "5 4")
    f.poly(bez, "none", BLUE, 5, False)
    for q in (p[0], p[3]): f.dot(q, 6)
    for q in (p[1], p[2]): f.dot(q, 5, "#FFFFFF", RED, 2.5)
    f.line(c, p[0], GREY, 1.2, "3 4"); f.line(c, p[3], GREY, 1.2, "3 4")
    f.text(345, 400, "handle length = k · r", 16, "start", mono=True); f.text(345, 428, f"k = {k:.4f}", 16, "start", mono=True)
    f.save()


def glyphs(s):
    """A few characters as polylines on a 4 by 6 grid, +y down."""
    g = {"1": [[(1, 1), (2, 0), (2, 6)], [(1, 6), (3, 6)]], "0": [[(1, 0), (3, 0), (4, 1), (4, 5), (3, 6), (1, 6), (0, 5), (0, 1), (1, 0)]],
         "k": [[(0, 0), (0, 6)], [(3, 2), (0, 4), (3, 6)]]}
    return [[(x + i * 5.6, y) for x, y in pl] for i, ch in enumerate(s) for pl in g[ch]], len(s) * 5.6 - 1.6, 6


def fig12():
    f = Fig("fig12_layer_palettes", 400)
    pals = (("Dark", "#1B2026", "#38414C", "#5CC8EE", "#8BE08F", "#FF7B72", "#E6EDF3"),
            ("Light", "#F8FAFC", "#DBE2EA", "#0369A1", "#15803D", "#DC2626", "#0F172A"),
            ("Print", "#FFFFFF", "#EEEEEE", "#111111", "#111111", "#111111", "#000000"))
    for i, (name, bg, grid, wire, body, pin, txt) in enumerate(pals):
        y = 8 + i * 130
        f.rect(12, y, 576, 122, bg, "#444444", 2, 8)
        for x in range(32, 580, 20): f.line((x, y + 3), (x, y + 119), grid, 1)
        for d in range(20, 120, 20): f.line((14, y + d), (586, y + d), grid, 1)
        m = y + 60
        f.line((92, m), (232, m), wire, 4); f.line((372, m), (512, m), wire, 4)
        f.rect(252, m - 20, 100, 40, "none", body, 3.5); f.line((232, m), (252, m), body, 3.5); f.line((352, m), (372, m), body, 3.5)
        f.rect(227, m - 5, 10, 10, pin, pin, 0); f.rect(367, m - 5, 10, 10, pin, pin, 0)
        f.text(302, m - 30, "R1", 16, bold=True, fill=txt); f.text(302, m + 42, "10k", 16, fill=txt); f.text(32, y + 26, name, 15, "start", True, fill=txt)
    f.save()


def fig13():
    f = Fig("fig13_nested_placement", 590)
    child, parent, pin = ((30, -10), 0, True), ((400, 200), 1, False), (0, 20)
    inner, world = place(pin, *child), place(place(pin, *child), *parent)
    comb = compose(parent, child)
    assert inner == (30, 10) and world == (390, 230) and comb == ((410, 230), 1, True) and place(pin, *comb) == world
    tri = [(-12, -14), (12, 0), (-12, 14)]
    frame = [(-50, -40), (60, -40), (60, 40), (-50, 40)]
    for y, title, P, tf in ((8, "Inside the amplifier", lambda p: (290 + p[0] * 2.6, 150 + p[1] * 2.6), lambda q: q),
                            (290, "On the sheet, turned by 90° and moved to (400, 200)", lambda p: (300 + (p[0] - 400) * 2, 432 + (p[1] - 200) * 2), lambda q: place(q, *parent))):
        f.panel(y, 274 if y == 8 else 292, title)
        f.poly([P(tf(p)) for p in frame], LGREY, "#444444", 2)
        o = P(tf((0, 0))); edge = 446 if y == 8 else 220
        side, anchor = (1, "start") if y == 8 else (-1, "end")
        f.line(o, (edge + side * 14, o[1]), GREY, 1.2, "3 4"); f.dot(o, 5)
        f.text(edge + side * 20, o[1] + 5, "(0, 0)" if y == 8 else "(400, 200)", 15, anchor, mono=True)
        t = [P(tf(place(p, *child))) for p in tri]; f.poly(t, LBLUE, BLUE, 3)
        c = P(tf(child[0])); e = P(tf(inner)); f.line(c, e, BLUE, 3); f.dot(c, 4, BLUE)
        f.line(e, (edge + side * 14, e[1]), RED, 1.2, "3 4"); f.dot(e, 7, RED)
        lab = "pin (30, 10)" if y == 8 else "pin (390, 230)"
        f.text(edge + side * 20, e[1] + 5, lab, 14, anchor, True, True, RED)
    f.save()


def fig13b():
    f = Fig("fig13b_text_unflip", 500)
    cases = (("flipped", 0, True), ("half turn", 2, False), ("quarter turn", 1, False))
    pls, w, h = glyphs("10k"); k = 5
    off = (4, 4)  # label position in symbol space, in glyph units
    for row, title in enumerate(("Drawn through the symbol's transform", "Drawn the right way round in the same box")):
        y = 8 + row * 246
        f.panel(y, 238, title, RED if row == 0 else GREEN)
        for c, (name, t, fl) in enumerate(cases):
            o = [(180, y + 70), (330, y + 160), (510, y + 60)][c]
            P = lambda p: (o[0] + p[0] * k, o[1] + p[1] * k)
            f.dot(P((0, 0)), 4, GREY)
            corners = [place((off[0] + x, off[1] + yy), turns=t, flip=fl) for x, yy in ((0, 0), (w, 0), (w, h), (0, h))]
            xs, ys = [q[0] for q in corners], [q[1] for q in corners]
            f.poly([P(q) for q in corners], "none", GREY, 1.2, True, "4 4")
            for pl in pls:
                if row == 0:
                    q = [place((off[0] + a, off[1] + b), turns=t, flip=fl) for a, b in pl]
                elif t % 2 == 0:
                    q = [(min(xs) + a, min(ys) + b) for a, b in pl]
                else:  # reads from bottom to top
                    q = [(min(xs) + b, max(ys) - a) for a, b in pl]
                f.poly([P(z) for z in q], "none", BLUE, 3.5, False)
            f.text([115, 290, 480][c], y + 222, name, 15)
    f.save()


def grid_step(base, zoom, min_px=12):
    while base * zoom < min_px:
        base *= 2
    return base


def fig14():
    f = Fig("fig14_adaptive_grid", 480)
    for i, zoom in enumerate((2, 1, .25)):
        y = 8 + i * 156
        step = grid_step(10, zoom); px = step * zoom
        f.panel(y, 148, f"zoom {zoom:g}: a line every {step} units, {px:g} points apart")
        x, n = 36, 0
        while x <= 566:
            world = n * step
            f.line((x, y + 44), (x, y + 124), BLUE if world % 80 == 0 else "#AAAAAA", 2.5 if world % 80 == 0 else 1.2)
            if world % 80 == 0 and x < 560: f.text(x, y + 142, str(world), 12) if zoom >= 1 or world % 320 == 0 else None
            x += px; n += 1
    f.save()


def fig16():
    f = Fig("fig16_stroke_to_pixels", 620)
    a, b, half = (2.2, 3.6), (10.8, 1.4), .9
    for i, title in enumerate(("1. The path: two points", "2. The outline: a shape with area", "3. The coverage of each pixel")):
        y = 8 + i * 202; f.panel(y, 194, title)
        k, o = 30, (105, y + 38)
        P = lambda p: (o[0] + p[0] * k, o[1] + p[1] * k)
        if i == 2:
            pixels(f, o[0], o[1], 13, 5, k, a, b, half)
            continue
        ang = math.degrees(math.atan2(-(b[1] - a[1]), b[0] - a[0]))
        if i == 1:
            out = arc_pts(b, half, ang - 90, 180) + arc_pts(a, half, ang + 90, 180)
            f.poly([P(p) for p in out], mix(.25), BLUE, 2.5)
        f.line(P(a), P(b), BLACK, 2, None if i == 0 else "5 4"); f.dot(P(a), 5, RED); f.dot(P(b), 5, RED)
    f.save()


def fig17():
    f = Fig("fig17_frame_loop", 330)
    box = lambda x, y, t, u, fill, col: (f.rect(x, y, 220, 78, fill, col, 2.5, 8), f.text(x + 110, y + 32, t, 16, bold=True), f.text(x + 110, y + 57, u, 14))
    box(30, 24, "Input arrives", "a move, a key, a wheel turn", LGREY, "#444444")
    box(350, 24, "Your code runs", "reads and changes the state", LBLUE, BLUE)
    box(350, 222, "A list of shapes", "for this frame only", LGREEN, GREEN)
    box(30, 222, "The GPU draws them", "then everything waits", LGREY, "#444444")
    f.arrow((250, 63), (350, 63)); f.arrow((460, 102), (460, 222)); f.arrow((350, 261), (250, 261)); f.arrow((140, 222), (140, 102))
    f.text(300, 168, "one frame", 15)
    f.save()


def fig18():
    f = Fig("fig18_tessellated_line", 300)
    a, b, half, fe = (90, 210), (510, 90), 26, 16
    n = math.hypot(b[0] - a[0], b[1] - a[1]); nx, ny = -(b[1] - a[1]) / n, (b[0] - a[0]) / n
    rows = [[(p[0] + nx * d, p[1] + ny * d) for p in (a, b)] for d in (-half - fe, -half, half, half + fe)]
    for i, fill in enumerate((mix(.25), mix(.85), mix(.25))):
        (p, q), (r, s) = rows[i], rows[i + 1]
        f.poly([p, q, s], fill, BLACK, 1.5); f.poly([p, s, r], fill, BLACK, 1.5)
    for r in rows:
        for p in r: f.dot(p, 5, RED)
    f.text(250, 60, "outer edge: transparent", 15); f.text(400, 262, "core: solid colour", 15)
    f.arrow((250, 70), (262, 112), BLACK, 1.8, 9); f.arrow((372, 246), (330, 152), BLACK, 1.8, 9)
    f.save()


def fig19():
    f = Fig("fig19_window_layouts", 560)
    f.panel(8, 270, "A wide window")
    f.rect(60, 50, 480, 212, LBLUE, BLACK, 2.5)
    f.rect(60, 50, 480, 24, LGREY, "#444444", 1.5); f.text(300, 67, "top bar", 13)
    for x, t in ((72, "parts"), (428, "properties")):
        f.rect(x, 112, 100, 108, "#FFFFFF", "#444444", 1.8, 6); f.text(x + 50, 134, t, 13)
    f.rect(190, 82, 220, 24, "#FFFFFF", "#444444", 1.8, 6); f.text(300, 99, "tools", 13)
    f.text(300, 176, "canvas", 16, bold=True); f.text(300, 198, "runs under the floating cards", 13)
    f.panel(290, 262, "A phone")
    f.rect(80, 324, 108, 220, LBLUE, BLACK, 2.5); f.rect(80, 324, 108, 18, LGREY, "#444444", 1.2); f.rect(80, 520, 108, 24, LGREY, "#444444", 1.2)
    f.text(134, 430, "canvas", 14, bold=True); f.text(134, 537, "tools", 12)
    f.rect(280, 374, 240, 116, LBLUE, BLACK, 2.5); f.rect(280, 374, 240, 14, LGREY, "#444444", 1.2); f.rect(484, 388, 36, 102, LGREY, "#444444", 1.2)
    f.text(380, 444, "canvas", 14, bold=True); f.text(502, 444, "tools", 12)
    f.save()


def fig20():
    f = Fig("fig20_bounding_tree", 420)
    boxes = [(40, 50, 60, 34), (70, 130, 44, 40), (130, 80, 50, 30), (60, 230, 70, 34), (150, 190, 40, 50), (110, 310, 64, 34),
             (330, 60, 60, 36), (430, 100, 46, 46), (500, 50, 50, 34), (350, 250, 56, 38), (460, 220, 60, 34), (420, 320, 50, 44)]
    union = lambda bs: (min(b[0] for b in bs), min(b[1] for b in bs), max(b[0] + b[2] for b in bs), max(b[1] + b[3] for b in bs))
    mid = lambda b: (b[0] + b[2] / 2, b[1] + b[3] / 2)
    q = (310, 200, 230, 110)
    over = lambda u: u[0] <= q[0] + q[2] and u[2] >= q[0] and u[1] <= q[1] + q[3] and u[3] >= q[1]
    seen = []

    def walk(bs, depth):
        u = union(bs); g = 12 - 5 * depth; live = over(u)
        if depth: f.rect(u[0] - g, u[1] - g, u[2] - u[0] + 2 * g, u[3] - u[1] + 2 * g, "none", [BLACK, BLACK, ORANGE][depth], [0, 2.5, 2][depth], 4, None if depth == 1 else "7 5")
        if len(bs) <= 3:
            for b in bs:
                hit = live and over((b[0], b[1], b[0] + b[2], b[1] + b[3])); seen.append(hit)
                f.rect(*b, mix(.35) if hit else LGREY, BLUE if hit else GREY, 2)
            return
        cs = [mid(b) for b in bs]
        ax = 0 if max(c[0] for c in cs) - min(c[0] for c in cs) >= max(c[1] for c in cs) - min(c[1] for c in cs) else 1
        s = sorted(bs, key=lambda b: mid(b)[ax]); m = len(s) // 2
        walk(s[:m], depth + 1); walk(s[m:], depth + 1)

    walk(boxes, 0)
    assert sum(seen) == 2
    f.rect(*q, "none", RED, 3.5); f.text(q[0] + q[2] / 2, q[1] - 12, "what the window shows", 14, bold=True, fill=RED)
    f.save()


def main() -> None:
    for fn in (fig01, fig02, fig03, fig04, fig08, fig09, fig10, fig11, fig11b, fig12, fig13, fig13b, fig14, fig16, fig17, fig18, fig19, fig20):
        fn()


if __name__ == "__main__":
    main()
