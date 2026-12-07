#!/usr/bin/env python3
"""Round 7: the author's "8[:] / 8[:]" mark, built on the exact Orbitron "8".

The 8 is the glyph outline of Orbitron (variable font, wght axis) instantiated at a weight.
Brackets and colon dots reuse the glyph's own corner curves: outer corners copy the 8's
outer corner (radius R), inner corners and dots copy the corner of its counters (radius r),
and every bar has the 8's stroke S.
"""
import json, os, sys
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.pens.basePen import decomposeQuadraticSegment

FONT, REPO, OUTJSON = sys.argv[1], sys.argv[2], sys.argv[3]
OFF = json.loads(sys.argv[4]) if len(sys.argv) > 4 else {}
OUT = os.path.join(REPO, "assets/brand/variants/r7")
os.makedirs(OUT, exist_ok=True)
ACCENT = "#82241f"

def f(v):
    s = f"{v:.2f}".rstrip("0").rstrip(".")
    return "0" if s in ("-0", "") else s

# ---------------------------------------------------------------- glyph
def glyph(weight):
    font = instantiateVariableFont(TTFont(FONT), {"wght": weight})
    gs = font.getGlyphSet()
    pen = DecomposingRecordingPen(gs)
    gs[font.getBestCmap()[ord("8")]].draw(pen)
    contours, cur = [], None
    for op, args in pen.value:
        if op == "moveTo":
            cur = [("M", args[0])]
        elif op == "lineTo":
            cur.append(("L", args[0]))
        elif op == "qCurveTo":
            start = cur[-1][-1]
            for ctrl, end in decomposeQuadraticSegment(args):
                cur.append(("Q", ctrl, end))
        elif op == "closePath":
            contours.append(cur)
    return contours

def last_pt(op):
    return op[-1]

def q_runs(contour):
    """Runs of consecutive quadratic segments: [(p_start, [(ctrl, end), ...])]."""
    runs, run, prev = [], None, None
    for op in contour + [contour[0]]:
        if op[0] == "Q":
            if run is None:
                run = (prev, [])
            run[1].append((op[1], op[2]))
        else:
            if run:
                runs.append(run)
            run = None
        prev = last_pt(op)
    if run:
        runs.append(run)
    return runs

def corner_shape(contour):
    """The bottom-left corner of a contour, relative to its corner point, from (R, 0) to (0, R)."""
    xs = [p for op in contour for p in [last_pt(op)]]
    x0, y0 = min(p[0] for p in xs), min(p[1] for p in xs)
    best = None
    for start, segs in q_runs(contour):
        pts = [start] + [e for _, e in segs]
        if min(p[0] for p in pts) == x0 and min(p[1] for p in pts) == y0:
            best = (start, segs)
    start, segs = best
    rel = lambda p: (p[0] - x0, p[1] - y0)
    seq = [(rel(start), None)] + [(rel(e), rel(c)) for c, e in segs]
    if seq[0][0][1] != 0:  # orient from the point on y = 0 to the point on x = 0
        pts = [rel(start)] + [rel(e) for _, e in segs]
        ctr = [rel(c) for c, _ in segs]
        pts, ctr = pts[::-1], ctr[::-1]
        seq = [(pts[0], None)] + [(pts[i + 1], ctr[i]) for i in range(len(ctr))]
    return [(c, e) for e, c in seq[1:]], seq[0][0][0]

class G:
    def __init__(self, weight):
        self.contours = glyph(weight)
        pts = [last_pt(op) for c in self.contours for op in c]
        self.x0 = min(p[0] for p in pts)
        self.w = max(p[0] for p in pts) - self.x0
        self.h = max(p[1] for p in pts)
        def area(c):
            xs, ys = [last_pt(o)[0] for o in c], [last_pt(o)[1] for o in c]
            return (max(xs) - min(xs)) * (max(ys) - min(ys))
        outer = max(self.contours, key=area)
        counters = [c for c in self.contours if c is not outer]
        self.outer_corner, self.R = corner_shape(outer)
        low = min(counters, key=lambda c: min(last_pt(o)[1] for o in c))
        self.inner_corner, self.r = corner_shape(low)
        self.S = min(last_pt(o)[0] for o in low) - self.x0
        self.counter_mid = sorted((min(last_pt(o)[1] for o in c) + max(last_pt(o)[1] for o in c)) / 2 for c in counters)

# ---------------------------------------------------------------- path building (font units, y up)
class P:
    def __init__(self):
        self.ops = []
    def M(self, x, y): self.ops.append(("M", (x, y))); return self
    def L(self, x, y): self.ops.append(("L", (x, y))); return self
    def Z(self): self.ops.append(("Z",)); return self
    def corner(self, shape, cx, cy, sx, sy, rev=False):
        """Append a corner whose shape runs (R,0)->(0,R) in the +,+ quadrant of (cx, cy),
        mirrored by sx, sy; rev walks it from (0,R) back to (R,0)."""
        mp = lambda p: (cx + sx * p[0], cy + sy * p[1])
        pts = [(self._R, 0)] + [e for _, e in shape]
        ctr = [c for c, _ in shape]
        if not rev:
            for c, e in shape:
                self.ops.append(("Q", mp(c), mp(e)))
        else:
            for i in range(len(shape) - 1, -1, -1):
                self.ops.append(("Q", mp(ctr[i]), mp(pts[i])))
        return self

def corner_path(p, shape, R, cx, cy, sx, sy, rev=False):
    p._R = R
    return p.corner(shape, cx, cy, sx, sy, rev)

def bracket(g, x, a, mirror_at=None):
    """Left bracket at x (font units), arm length a; mirrored around mirror_at for the right one."""
    S, R, r, H = g.S, g.R, g.r, g.h
    oc, ic = g.outer_corner, g.inner_corner
    p = P()
    p.M(x + R, 0).L(x + a, 0).L(x + a, S).L(x + S + r, S)
    corner_path(p, ic, r, x + S, S, 1, 1)                 # inner bottom: (S+r,S) -> (S,S+r)
    p.L(x + S, H - S - r)
    corner_path(p, ic, r, x + S, H - S, 1, -1, rev=True)   # inner top: (S,H-S-r) -> (S+r,H-S)
    p.L(x + a, H - S).L(x + a, H).L(x + R, H)
    corner_path(p, oc, R, x, H, 1, -1)                    # outer top: (R,H) -> (0,H-R)
    p.L(x, R)
    corner_path(p, oc, R, x, 0, 1, 1, rev=True)           # outer bottom: (0,R) -> (R,0)
    p.Z()
    if mirror_at is not None:
        p.ops = [(o[0],) + tuple((2 * mirror_at - q[0], q[1]) for q in o[1:]) for o in p.ops]
    return p.ops

def dot(g, cx, cy, D, shape="squircle"):
    r = g.r
    x, y = cx - D / 2, cy - D / 2
    if shape == "circle":
        return ("circle", cx, cy, D / 2)
    p = P()
    p.M(x + r, y).L(x + D - r, y)
    corner_path(p, g.inner_corner, r, x + D, y, -1, 1, rev=False)   # (D-r,0)->(D,r)
    p.L(x + D, y + D - r)
    corner_path(p, g.inner_corner, r, x + D, y + D, -1, -1, rev=True)
    p.L(x + r, y + D)
    corner_path(p, g.inner_corner, r, x, y + D, 1, -1, rev=False)
    p.L(x, y + r)
    corner_path(p, g.inner_corner, r, x, y, 1, 1, rev=True)
    p.Z()
    return p.ops

def eight(g, x, y):
    out = []
    for c in g.contours:
        out += [(o[0],) + tuple((q[0] - g.x0 + x, q[1] + y) for q in o[1:]) for o in c] + [("Z",)]
    return out

def shift_ops(ops, dx, dy):
    return [(o[0],) + tuple((q[0] + dx, q[1] + dy) for q in o[1:]) for o in ops]

# ---------------------------------------------------------------- composition
def group(g, x, y, gi, D, dots="squircle"):
    """'[:]' at (x, y): returns (bracket ops, dot items), width."""
    a = g.arm
    width = 2 * a + 2 * gi + D
    br = shift_ops(bracket(g, x, a) + bracket(g, x, a, mirror_at=x + width / 2), 0, y)
    cx = x + width / 2
    dts = []
    for m in g.counter_mid:
        d = dot(g, cx, y + m, D, dots)
        dts.append(d if d[0] == "circle" else d)
    return br, dts, width

def compose(weight, gap_k, dot_k, dots="squircle", rows=2, cols=1, only_colon=False):
    g = G(weight)
    gap = gap_k * g.S
    # Square bbox: the "[:]" block takes what is left of the square next to the 8:
    # block = (2h + gap) - w8 - gap = 2h - w8. The dot stays dot_k * S; the straight part of
    # each arm and the bracket-to-dot gap are one length x, solved so the block fits exactly:
    # 2 (R + x) + 2 x + D = block.
    D = dot_k * g.S
    block = 2 * g.h - g.w
    x_ = (block - 2 * g.R - D) / 4
    gi = x_
    g.arm = g.R + x_
    main, acc = [], []
    x = 0
    row_w = 0
    for row in range(rows):
        y = (rows - 1 - row) * (g.h + gap)  # font y-up: first row on top
        x = 0
        for col in range(cols):
            if not only_colon:
                main += eight(g, x, y)
                x += g.w + gap
            br, dts, w = group(g, x, y, gi, D, dots)
            main += br
            acc += dts
            x += w + gap
        row_w = x - gap
    total_h = rows * g.h + (rows - 1) * gap
    g.gi, g.D = gi, D
    return g, main, acc, row_w, total_h

# ---------------------------------------------------------------- SVG
def to_d(ops, s, ox, oy, H):
    tx = lambda p: (ox + s * p[0], oy + s * (H - p[1]))
    out = []
    for o in ops:
        if o[0] == "Z":
            out.append("Z")
        elif o[0] in "ML":
            x, y = tx(o[1]); out.append(f"{o[0]}{f(x)} {f(y)}")
        elif o[0] == "Q":
            (cx, cy), (x, y) = tx(o[1]), tx(o[2]); out.append(f"Q{f(cx)} {f(cy)} {f(x)} {f(y)}")
    return "".join(out)

def items_d(items, s, ox, oy, H):
    d = ""
    for it in items:
        if isinstance(it, tuple) and it and it[0] == "circle":
            _, cx, cy, rr = it
            X, Y, RR = ox + s * cx, oy + s * (H - cy), s * rr
            d += (f"M{f(X-RR)} {f(Y)}A{f(RR)} {f(RR)} 0 1 1 {f(X+RR)} {f(Y)}"
                  f"A{f(RR)} {f(RR)} 0 1 1 {f(X-RR)} {f(Y)}Z")
        else:
            d += to_d(it, s, ox, oy, H)
    return d

def render(key, comment, weight, gap_k, dot_k, dots="squircle", rows=2, cols=1, only_colon=False,
           duo=False, box=(64, 64), fill=56):
    g, main, acc, W, H = compose(weight, gap_k, dot_k, dots, rows, cols, only_colon)
    bw, bh = box
    s = min(fill / W, fill * bh / bw / H) if bw == bh else (bh - 8) / H
    ox, oy = (bw - s * W) / 2, (bh - s * H) / 2  # centred by the bounding box, not by mass
    md = to_d(main, s, ox, oy, H)
    ad = items_d(acc, s, ox, oy, H)
    rows_ = [f'  <path fill-rule="evenodd" d="{md + ("" if duo else ad)}"/>']
    if duo:
        rows_.append(f'  <path class="porter-accent" style="fill:var(--porter-accent, {ACCENT})" d="{ad}"/>')
    text = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {f(bw)} {f(bh)}" role="img" '
            f'aria-label="Porter" fill="currentColor">\n  <title>Porter</title>\n  <!-- {comment} -->\n'
            + "\n".join(rows_) + "\n</svg>\n")
    meta = dict(S=g.S * s, R=g.R * s, r=g.r * s, gap=gap_k * g.S * s, D=g.D * s, gi=g.gi * s, D_S=g.D / g.S, ratio=W / H, scale=s,
                ox=ox, oy=oy, W=W * s, H=H * s, weight=weight, w8=0 if only_colon else g.w * s,
                a=g.arm * s, h=g.h * s, mids=[(g.h - m) * s for m in g.counter_mid][::-1])
    return text, meta

VARIANTS = [
    # key, title, kwargs, idea
    ("8080", "8[:] / 8[:] — чистовик", dict(weight=400, gap_k=1.5, dot_k=1.5),
     "Ровно по эскизу: Orbitron вес 400, габарит — квадрат. Зазоры 8↔[ и между строками 1.5 штриха, точка 1.5 штриха, прямой участок плеча = зазор скобка↔точка ≈ 1.07 штриха."),
    ("8080-bold", "Жирный", dict(weight=600, gap_k=1.5, dot_k=1.5),
     "Тот же знак на весе 600: штрих в 1.4 раза толще, знак держится на 32 px."),
    ("8080-tight", "Плотный", dict(weight=400, gap_k=1.0, dot_k=1.5),
     "Зазоры 8↔[ и между строками равны штриху: четыре глифа собираются в один блок, знак крупнее в плашке."),
    ("8080-round", "Круглые точки", dict(weight=400, gap_k=1.5, dot_k=1.5, dots="circle"),
     "Точки двоеточия — круги того же размера: мягче, но выпадают из прямоугольной системы Orbitron."),
    ("8080-duo", "Два цвета", dict(weight=400, gap_k=1.5, dot_k=1.5, duo=True),
     "Точки двоеточия — отдельным слоем ван-дейк #82241f (class porter-accent, как в раунде 5)."),
    ("colon", "[:] — малый знак", dict(weight=600, gap_k=1.5, dot_k=1.5, rows=1, only_colon=True, fill=52),
     "Для 16–24 px: только «[:]» в той же геометрии и на весе 600 — квадратный силуэт без восьмёрок."),
    ("colon-duo", "[:] — малый знак, два цвета", dict(weight=600, gap_k=1.5, dot_k=1.5, rows=1, only_colon=True, fill=52, duo=True),
     "Малый знак с красным двоеточием."),
]

def main():
    out = []
    for key, title, kw, idea in VARIANTS:
        text, meta = render(key, f"r7 {key}: Orbitron wght {kw['weight']}, see README.md", **kw)
        open(os.path.join(OUT, f"porter-mark-{key}.svg"), "w").write(text)
        out.append(dict(key=key, title=title, idea=idea, svg=text, meta=meta))
    # one-line lockup for the header: 8[:]8[:], height 64
    g, main_, acc, W, H = compose(400, 1.5, 1.5, rows=1, cols=2)
    bw = 8 + W * (64 - 8) / H
    text, meta = render("8080-line", "r7 8080-line: one row for the header, Orbitron wght 400",
                        weight=400, gap_k=1.5, dot_k=1.5, rows=1, cols=2, box=(round(bw, 2), 64))
    open(os.path.join(OUT, "porter-lockup-8080-line.svg"), "w").write(text)
    out.append(dict(key="8080-line", title="8[:]8[:] — одна строка", idea="Строка для шапки рядом со словом porter; это не квадратный знак, а надпись-локап.", svg=text, meta=meta))
    json.dump(out, open(OUTJSON, "w"), ensure_ascii=False)
    for o in out:
        print(o["key"], {k: round(v, 2) if isinstance(v, float) else v for k, v in o["meta"].items()})

main()
