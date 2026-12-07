#!/usr/bin/env python3
"""Rounds 7-8: Porter marks built on the exact Orbitron "8" (round-8 variants at the end).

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


# ================================================================ round 8
# (appended to the round-7 helpers; FONT, REPO, OUTJSON come from argv as above)
R8 = os.path.join(REPO, "assets/brand/variants/r8")
os.makedirs(R8, exist_ok=True)

def counters(g):
    """Bounding boxes of the 8's two counters, lower first: (x0, y0, x1, y1)."""
    boxes = []
    for c in g.contours:
        xs, ys = [last_pt(o)[0] for o in c], [last_pt(o)[1] for o in c]
        boxes.append((min(xs), min(ys), max(xs), max(ys)))
    outer = max(boxes, key=lambda b: (b[2] - b[0]) * (b[3] - b[1]))
    return sorted([b for b in boxes if b != outer], key=lambda b: b[1])

def refresh(g):
    pts = [last_pt(op) for c in g.contours for op in c]
    g.w = max(p[0] for p in pts) - g.x0
    g.h = max(p[1] for p in pts)
    g.counter_mid = sorted((b[1] + b[3]) / 2 for b in counters(g))

def stretch(g, add_h, add_w=0.0):
    """Lengthen only straight segments: cut the outline at the middle of each counter (only
    vertical straights cross there) and at the vertical centre line (only horizontal bars
    cross there), then move everything beyond a cut. Corner curves move rigidly, so R, r
    and the stroke S stay exactly Orbitron's. add_h is split between the two halves."""
    lo, hi = counters(g)
    ycl, ych = (lo[1] + lo[3]) / 2, (hi[1] + hi[3]) / 2
    xc = g.x0 + g.w / 2
    dh = add_h / 2
    def mv(p):
        x, y = p
        return (x + (add_w if x > xc else 0), y + (dh if y > ycl else 0) + (dh if y > ych else 0))
    g.contours = [[(o[0],) + tuple(mv(q) for q in o[1:]) for o in c] for c in g.contours]
    refresh(g)
    return g

def rect_dot(g, cx, cy, Wd, Hd):
    """A rounded rectangle with the counter's corner curve (radius r) on all four corners."""
    r = g.r
    x, y = cx - Wd / 2, cy - Hd / 2
    p = P()
    p.M(x + r, y).L(x + Wd - r, y)
    corner_path(p, g.inner_corner, r, x + Wd, y, -1, 1)
    p.L(x + Wd, y + Hd - r)
    corner_path(p, g.inner_corner, r, x + Wd, y + Hd, -1, -1, rev=True)
    p.L(x + r, y + Hd)
    corner_path(p, g.inner_corner, r, x, y + Hd, 1, -1)
    p.L(x, y + r)
    corner_path(p, g.inner_corner, r, x, y, 1, 1, rev=True)
    p.Z()
    return p.ops

def finish(key, comment, g, main, acc, W, H, duo=False):
    s = 56 / max(W, H)
    ox, oy = (64 - s * W) / 2, (64 - s * H) / 2      # centred by the bounding box
    md, ad = to_d(main, s, ox, oy, H), items_d(acc, s, ox, oy, H)
    rows = [f'  <path fill-rule="evenodd" d="{md + ("" if duo else ad)}"/>']
    if duo:
        rows.append(f'  <path class="porter-accent" style="fill:var(--porter-accent, {ACCENT})" d="{ad}"/>')
    text = ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" role="img" aria-label="Porter" '
            f'fill="currentColor">\n  <title>Porter</title>\n  <!-- {comment} -->\n' + "\n".join(rows) + "\n</svg>\n")
    open(os.path.join(R8, f"porter-mark-{key}.svg"), "w").write(text)
    return text, dict(ratio=W / H, S=g.S * s, units_per_px16=s * 64 / 16)

# ---------------------------------------------------------------- variant 1: one row "8[:]"
def line(weight, w8_target=None):
    g = G(weight)
    if w8_target is not None:
        stretch(g, 0, w8_target - g.w)                 # narrow (or widen) by the bars only
    gap, D = 1.5 * g.S, 1.5 * g.S
    xa = (g.w - 2 * g.R - D) / 4                      # "[:]" block as wide as the 8
    g.arm = g.R + xa
    W = 2 * g.w + gap
    stretch(g, W - g.h)                               # height = width, verticals only
    main = eight(g, 0, 0)
    br, dts, bw = group(g, g.w + gap, 0, xa, D)
    main += br
    Wt = g.w + gap + bw
    return g, main, dts, Wt, g.h, dict(gap=gap / g.S, inner=xa / g.S, D=D / g.S, w8=g.w, h=g.h)

# ---------------------------------------------------------------- variant 2: one square 8
def square8(weight, dot="sq", k=1.5):
    g = G(weight)
    stretch(g, g.w - g.h)                             # 727 x 721 -> square, verticals only
    main = eight(g, 0, 0)
    acc = []
    for b in counters(g):
        cx, cy = (b[0] + b[2]) / 2 - g.x0, (b[1] + b[3]) / 2
        if dot == "sq":
            acc.append(dot_sq(g, cx, cy, k * g.S))
        elif dot == "round":
            acc.append(("circle", cx, cy, k * g.S / 2))
        elif dot == "bar":                             # equal gap S to every counter wall
            acc.append(rect_dot(g, cx, cy, (b[2] - b[0]) - 2 * g.S, (b[3] - b[1]) - 2 * g.S))
    return g, main, acc, g.w, g.h, dict(D=k * g.S / g.S)

def dot_sq(g, cx, cy, D):
    return dot(g, cx, cy, D)

R8V = [
    ("line-tall", "1A · строка, вытянута", "line", dict(weight=400),
     "«8» и «[:]» в одну строку; квадрат получен только удлинением вертикальных прямых. Ширины Orbitron не тронуты, восьмёрка становится высокой (≈ 1 : 2.2)."),
    ("line-narrow", "1B · строка, сужена и вытянута", "line", dict(weight=400, w8_target=560),
     "Сначала горизонтальные перекладины 8 укорочены (ширина 727 → 560), потом вертикали удлинены до квадрата: восьмёрка менее вытянутая (≈ 1 : 2.1), скобки уже."),
    ("line-bold", "1C · строка, вес 700", "line", dict(weight=700),
     "Тот же приём на весе 700: толще штрих — меньше «пустых» вертикалей; вытяжка та же, по высоте."),
    ("eight-dot", "2A · одна 8, точки 1.5 S", "eight", dict(weight=400, dot="sq", k=1.5),
     "Весь квадрат — одна восьмёрка (727 × 721 → 727 × 727 удлинением вертикалей на 6 единиц), в каждом счётчике — точка двоеточия 1.5 S с радиусом счётчика."),
    ("eight-dot-lg", "2B · одна 8, точки 2 S", "eight", dict(weight=400, dot="sq", k=2.0),
     "Точки 2 S: зазор точка↔стенка сверху и снизу ≈ 0.4 S, на 16 px точки заметнее."),
    ("eight-round", "2C · одна 8, круглые точки", "eight", dict(weight=400, dot="round", k=2.0),
     "Круглые точки диаметром 2 S: мягче, двоеточие читается сильнее, но выпадает из прямоугольной системы Orbitron."),
    ("eight-duo", "2D · одна 8, два цвета", "eight", dict(weight=400, dot="sq", k=2.0, duo=True),
     "Точки 2 S отдельным слоем ван-дейк #82241f (class porter-accent)."),
    ("eight-bar", "2E · одна 8, равный зазор", "eight", dict(weight=400, dot="bar"),
     "Точка, равноудалённая от стенок счётчика на S со всех сторон: при широком счётчике это уже не точка, а полоса — показано для честности."),
]

LOOKS = {
    "line": dict(look="Высокая узкая цифра 8 и квадратные скобки с двоеточием в одну строку — как разряд семисегментного табло.",
                 queries=["8[:] logo", "tall digit 8 icon", "seven segment 8 logo", "8 bracket colon logo"],
                 wear="средняя", why="Высокая восьмёрка — образ цифрового табло; скобки с двоеточием рядом редки, но вытянутая цифра выглядит как шрифт табло, а не как знак."),
    "eight": dict(look="Широкая квадратная цифра 8 Orbitron, в каждом из двух счётчиков — точка: «8» и «:» одним символом.",
                  queries=["digital 8 logo", "8 with dots inside logo", "square 8 icon", "hourglass icon square", "battery icon", "snowman icon", "database icon"],
                  wear="средняя", why="Квадратная 8 из двух скруглённых прямоугольников близка к иконкам «база данных/сервер» и к цифре 8 в любом техно-шрифте; точки внутри уводят от них — от песочных часов и снеговика силуэт далёк (у них сужение/круги)."),
}

def r8main():
    out = []
    old = open(os.path.join(REPO, "assets/brand/variants/r7/porter-mark-8080.svg")).read()
    out.append(dict(key="r7-8080", title="r7 · 8080 (прошлая итерация)", kind="r7", idea="Две строки 8[:] / 8[:], вес 400, габарит квадрат (коммит 9063675).", svg=old, meta=dict(ratio=1.0, S=2.93)))
    for key, title, kind, kw, idea in R8V:
        duo = kw.pop("duo", False)
        if kind == "line":
            g, main, acc, W, H, info = line(**kw)
        else:
            g, main, acc, W, H, info = square8(**kw)
        text, meta = finish(key, f"r8 {key}: Orbitron v2.001 wght {kw['weight']}, see README.md", g, main, acc, W, H, duo)
        meta.update({k: v for k, v in info.items() if not isinstance(v, (list, dict))})
        out.append(dict(key=key, title=title, kind=kind, idea=idea, svg=text, meta=meta, **LOOKS[kind]))
    json.dump(out, open(OUTJSON, "w"), ensure_ascii=False)
    for o in out:
        print(o["key"], {k: round(v, 3) if isinstance(v, float) else v for k, v in o["meta"].items()})

r8main()
