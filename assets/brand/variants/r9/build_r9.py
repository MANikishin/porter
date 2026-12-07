#!/usr/bin/env python3
"""Rounds 7-9: Porter marks built on exact Orbitron outlines (round-9 wordmark at the end).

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
def glyph(weight, ch="8"):
    font = instantiateVariableFont(TTFont(FONT), {"wght": weight})
    gs = font.getGlyphSet()
    pen = DecomposingRecordingPen(gs)
    gs[font.getBestCmap()[ord(ch)]].draw(pen)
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
    def __init__(self, weight, ch="8"):
        self.contours = glyph(weight, ch)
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


# ================================================================ round 9
# Wordmark PORTER and the short mark P[:]: Orbitron letters, the O replaced by "[:]"
# closed with accent bridges. Appended to the round-7 helpers (glyph(), G, corners, P, to_d...).
R9 = os.path.join(REPO, "assets/brand/variants/r9")
os.makedirs(R9, exist_ok=True)
DARK_ACCENT = "#cf6355"   # bridge colour for the dark plate #28353b (3.35:1); #82241f there is 1.34:1

def advance(weight, ch):
    font = instantiateVariableFont(TTFont(FONT), {"wght": weight})
    return font["hmtx"][font.getBestCmap()[ord(ch)]][0]

def bbox(contours):
    pts = [last_pt(op) for c in contours for op in c]
    return min(p[0] for p in pts), min(p[1] for p in pts), max(p[0] for p in pts), max(p[1] for p in pts)

def move(contours, dx, dy=0):
    return [[(o[0],) + tuple((q[0] + dx, q[1] + dy) for q in o[1:]) for o in c] for c in contours]

def flat(contours):
    out = []
    for c in contours:
        out += c + [("Z",)]
    return out

def cut_move(contours, ycuts, xcut=None, dx=0.0):
    """Lengthen straight segments only: points above each y cut move up by its amount, points
    right of the x cut move right by dx. Cuts are placed where only straights cross."""
    def mv(p):
        x, y = p
        y2 = y + sum(d for yc, d in ycuts if y > yc)
        x2 = x + (dx if xcut is not None and x > xcut else 0)
        return (x2, y2)
    return [[(o[0],) + tuple(mv(q) for q in o[1:]) for o in c] for c in contours]

def oblock(go, x, w, h, dot_fr=(0.28, 0.715)):
    """'[:]' closed by bridges in the box x..x+w, 0..h. Returns (main ops, accent ops, dots)."""
    S, R, r = go.S, go.R, go.r
    D = 1.5 * S
    xa = (w - 2 * R - D) / 4
    go.arm, go.h = R + xa, h
    main = bracket(go, x, go.arm) + bracket(go, x, go.arm, mirror_at=x + w / 2)
    bridges = [("M", (x + go.arm, 0)), ("L", (x + w - go.arm, 0)), ("L", (x + w - go.arm, S)),
               ("L", (x + go.arm, S)), ("Z",),
               ("M", (x + go.arm, h - S)), ("L", (x + w - go.arm, h - S)), ("L", (x + w - go.arm, h)),
               ("L", (x + go.arm, h)), ("Z",)]
    dots = [dot(go, x + w / 2, f * h, D) for f in dot_fr]
    return main, bridges, dots, dict(S=S, R=R, r=r, D=D, inner=xa, arm=go.arm, w=w, h=h)

def p_glyph(weight):
    return glyph(weight, "P")

def write(name, comment, W, H, main, bridges, dots, mono, box=None, pad=0.0, fill=None):
    """Write an SVG. box=None: viewBox hugs the drawing plus pad; box=64: square 64 with fill."""
    if box:
        s = fill / max(W, H)
        bw = bh = box
        ox, oy = (bw - s * W) / 2, (bh - s * H) / 2
    else:
        s = (64 - 2 * pad) / H
        bw, bh = W * s + 2 * pad, 64
        ox, oy = pad, pad
    md = to_d(main, s, ox, oy, H) + items_d(dots, s, ox, oy, H)
    bd = to_d(bridges, s, ox, oy, H)
    rows = [f'  <path fill-rule="evenodd" d="{md}"/>']
    if mono:
        rows.append(f'  <path d="{bd}"/>')
    else:
        rows.append(f'  <path class="porter-accent" style="fill:var(--porter-accent, {ACCENT})" d="{bd}"/>')
    text = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {f(bw)} {f(bh)}" role="img" '
            f'aria-label="Porter" fill="currentColor">\n  <title>Porter</title>\n  <!-- {comment} -->\n'
            + "\n".join(rows) + "\n</svg>\n")
    open(os.path.join(R9, name), "w").write(text)
    write.last = (s, ox, oy)
    return text, s

def overlay(info, H):
    """Circles R and r and the stroke S on the left bracket and the top dot, in viewBox units."""
    s, ox, oy = write.last
    X = lambda fx: ox + s * fx
    Y = lambda fy: oy + s * (H - fy)
    bx, w, R, r, S, D = info["bx"], info["w"], info["R"], info["r"], info["S"], info["D"]
    cx, cy = bx + w / 2, 0.715 * H
    return dict(
        R=[[X(bx + R), Y(H - R), s * R]],
        r=[[X(bx + S + r), Y(H - S - r), s * r], [X(cx - D / 2 + r), Y(cy + D / 2 - r), s * r]],
        S=[[X(bx), Y(H * 0.5), s * S]],
    )

# ---------------------------------------------------------------- wordmark
def wordmark(weight=400):
    go = G(weight, "O")
    pen, main, bridges, dots, info = 0, [], [], [], {}
    for ch in "PORTER":
        if ch == "O":
            cs = glyph(weight, "O")
            x0, _, x1, y1 = bbox(cs)
            m, b, d, info = oblock(go, pen + x0, x1 - x0, y1)
            main += m; bridges += b; dots += d
        else:
            main += flat(move(glyph(weight, ch), pen))
        pen += advance(weight, ch)
    x0, y0, x1, y1 = bbox([[o for o in main if o[0] != "Z"]])
    main = [(o[0],) + tuple((q[0] - x0, q[1]) for q in o[1:]) for o in main]
    bridges = [(o[0],) + tuple((q[0] - x0, q[1]) for q in o[1:]) for o in bridges]
    dots = [[(o[0],) + tuple((q[0] - x0, q[1]) for q in o[1:]) for o in d] for d in dots]
    return main, bridges, dots, x1 - x0, y1, info

# ---------------------------------------------------------------- short mark P[:]
def short(weight=400, narrow=0.0, square=True):
    """P[:]: P and the closed O box side by side (advance of P from the font). narrow shortens
    the horizontal bars of P and the O box by that many units each; square stretches the
    verticals until width = height."""
    go = G(weight, "O")
    pc = p_glyph(weight)
    px0, _, px1, ph = bbox(pc)
    counters = [bbox([c]) for c in pc if bbox([c]) != (px0, 0, px1, ph)]
    cnt = max(counters, key=lambda b: (b[2] - b[0]) * (b[3] - b[1]))
    if narrow:
        pc = cut_move(pc, [], xcut=(cnt[0] + cnt[2]) / 2, dx=-narrow)
    adv = advance(weight, "P") - narrow
    oc = glyph(weight, "O")
    ox0, _, ox1, oh = bbox(oc)
    ow = ox1 - ox0 - narrow
    W = adv + ox0 + ow - px0
    H = ph
    if square:
        add = W - H
        leg_mid = (cnt[1] - go.S) / 2              # middle of the leg below the bowl
        bowl_mid = (cnt[1] + cnt[3]) / 2           # middle of the bowl's counter
        pc = cut_move(pc, [(leg_mid, add / 2), (bowl_mid, add / 2)])
        H = ph + add
    main = flat(move(pc, -px0))
    bx = adv + ox0 - px0
    m, b, d, info = oblock(go, bx, ow, H)
    info.update(bx=bx)
    return main + m, b, d, W, H, info

def r9main():
    out = {}
    m, b, d, W, H, info = wordmark(400)
    for mono in (False, True):
        name = "porter-wordmark" + ("-mono" if mono else "") + ".svg"
        t, s = write(name, "r9 wordmark PORTER, Orbitron v2.001 wght 400; O = [:] with bridges; see README.md",
                     W, H, m, b, d, mono, pad=8)
        out[name] = dict(svg=t, ratio=W / H, S=info["S"] * s)
    variants = [
        ("porter-mark-p.svg", "P[:] — основной: сужен на 150 и вытянут", dict(weight=400, narrow=150)),
        ("porter-mark-p-tall.svg", "P[:] — только вытянут", dict(weight=400)),
        ("porter-mark-p-16.svg", "P[:] для 16 px: вес 600, сужен и вытянут", dict(weight=600, narrow=150)),
    ]
    for name, title, kw in variants:
        m, b, d, W, H, info = short(**kw)
        for mono in (False, True):
            nm = name.replace(".svg", "-mono.svg") if mono else name
            t, s = write(nm, f"r9 {title}, Orbitron v2.001 wght {kw['weight']}; see README.md",
                         W, H, m, b, d, mono, box=64, fill=56)
            out[nm] = dict(svg=t, ratio=W / H, S=info["S"] * s, title=title, inner=info["inner"] / info["S"],
                           overlay=overlay(info, H))
    m, b, d, W, H, info = short(400, square=False)
    t, s = write("porter-mark-p-natural.svg", "r9 P[:] natural proportions (not square), for reference",
                 W, H, m, b, d, False, box=64, fill=56)
    out["porter-mark-p-natural.svg"] = dict(svg=t, ratio=W / H, S=info["S"] * s, title="P[:] без растяжения (справка)")
    json.dump(out, open(OUTJSON, "w"), ensure_ascii=False)
    for k, v in out.items():
        print(k, round(v["ratio"], 3), "S", round(v["S"], 2), "inner", round(v.get("inner", info["inner"] / info["S"]), 2))

r9main()
