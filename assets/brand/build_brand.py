#!/usr/bin/env python3
"""Porter brand files (assets/brand): the PORTER wordmark and the P[:] mark on exact Orbitron
outlines. Helpers come from the emblem rounds 7-9; the final build is at the end.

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
R9 = None  # round-9 candidate output not used by the final build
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


# ================================================================ final brand files
# Writes assets/brand/porter-wordmark*.svg and porter-mark*.svg from Orbitron and checks them.
import io, re
import pathops
from fontTools.svgLib.path import parse_path
from fontTools.pens.recordingPen import RecordingPen
from fontTools.ttLib.removeOverlaps import removeOverlaps

BRAND = os.path.join(REPO, "assets/brand")
_glyph_raw = glyph

def glyph(weight, ch="8"):
    """Orbitron outline with overlapping contours merged (R's leg overlaps its bowl: with
    even-odd filling the overlap would be cut out as a thin gap)."""
    font = instantiateVariableFont(TTFont(FONT), {"wght": weight})
    removeOverlaps(font)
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
            for ctrl, end in decomposeQuadraticSegment(args):
                cur.append(("Q", ctrl, end))
        elif op == "closePath":
            contours.append(cur)
    return contours

def area(d, fill):
    p = pathops.Path(fillType=fill)
    pen = p.getPen()
    parse_path(d, pen)
    return abs(pathops.simplify(p, fix_winding=False).area)

def check_no_gaps(name, text):
    """Every path must fill the same area under even-odd and non-zero rules: overlapping
    subpaths (which even-odd cuts into gaps) would make them differ."""
    for d in re.findall(r' d="([^"]+)"', text):
        eo = area(d, pathops.FillType.EVEN_ODD)
        nz = area(d, pathops.FillType.WINDING)
        if abs(eo - nz) > 1e-3 * max(nz, 1):
            raise SystemExit(f"{name}: overlapping subpaths, even-odd {eo:.3f} vs non-zero {nz:.3f}")
    return True

def write_final(name, comment, W, H, main, bridges, dots, mono, box=None, pad=0.0, fill=None):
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
    if mono:
        # bridges in the same path as the letters: shared edges render without a seam
        rows = [f'  <path fill-rule="evenodd" d="{md}{bd}"/>']
    else:
        # bridges under the letters, reaching into the bracket ends, so no background shows
        # between the red and the light; the brackets drawn on top cover the overlap
        rows = [f'  <path class="porter-accent" style="fill:var(--porter-accent, {ACCENT})" d="{bd}"/>',
                f'  <path fill-rule="evenodd" d="{md}"/>']
    text = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {f(bw)} {f(bh)}" role="img" '
            f'aria-label="Porter" fill="currentColor">\n  <title>Porter</title>\n  <!-- {comment} -->\n'
            + "\n".join(rows) + "\n</svg>\n")
    check_no_gaps(name, text)
    open(os.path.join(BRAND, name), "w").write(text)
    return text, s

def oblock_final(go, x, w, h, overlap, dot_k=1.5, even=False):
    """The O as '[:]' with bridges reaching `overlap` into each bracket end (hidden under it).
    dot_k: dot size in strokes. even=False puts the dots at 28 % / 71.5 % of the height (the
    approved weight-400 look); even=True leaves the same gap x around each dot on all sides
    (bracket, bridge, other dot) - used at weight 600, where 1.5 S dots do not fit the height."""
    S, R = go.S, go.R
    D = dot_k * S
    xa = (w - 2 * R - D) / 4
    go.arm, go.h = R + xa, h
    main = bracket(go, x, go.arm) + bracket(go, x, go.arm, mirror_at=x + w / 2)
    ys = [S + xa + D / 2, h - S - xa - D / 2] if even else [0.28 * h, 0.715 * h]
    dots = [dot(go, x + w / 2, y, D) for y in ys]
    lo_gap = ys[0] - D / 2 - S
    if lo_gap <= 0 or ys[1] - ys[0] <= D:
        raise SystemExit(f"dots do not fit: gap to bridge {lo_gap:.1f}, between dots {ys[1] - ys[0] - D:.1f}")
    info = dict(S=S, R=R, r=go.r, D=D, inner=xa, arm=go.arm, w=w, h=h)
    a = go.arm
    bridges = [("M", (x + a - overlap, 0)), ("L", (x + w - a + overlap, 0)), ("L", (x + w - a + overlap, go.S)),
               ("L", (x + a - overlap, go.S)), ("Z",),
               ("M", (x + a - overlap, h - go.S)), ("L", (x + w - a + overlap, h - go.S)),
               ("L", (x + w - a + overlap, h)), ("L", (x + a - overlap, h)), ("Z",)]
    return main, bridges, dots, info

def build_word(weight, overlap):
    go = G(weight, "O")
    pen, main, bridges, dots = 0, [], [], []
    for ch in "PORTER":
        if ch == "O":
            x0, _, x1, y1 = bbox(glyph(weight, "O"))
            m, b, d, _ = oblock_final(go, pen + x0, x1 - x0, y1, overlap(go))
            main += m; bridges += b; dots += d
        else:
            main += flat(move(glyph(weight, ch), pen))
        pen += advance(weight, ch)
    return main, bridges, dots

def build_short(weight, overlap, **dot_kw):
    go = G(weight, "O")
    pc = glyph(weight, "P")
    px0, _, _, ph = bbox(pc)
    ox0, _, ox1, oh = bbox(glyph(weight, "O"))
    adv = advance(weight, "P")
    m, b, d, _ = oblock_final(go, adv + ox0, ox1 - ox0, oh, overlap(go), **dot_kw)
    return flat(pc) + m, b, d

def normalise(main, bridges, dots, mono):
    allpts = [q for o in main + (bridges if mono else []) if o[0] != "Z" for q in o[1:]]
    allpts += [q for d in dots for o in d if o[0] != "Z" for q in o[1:]]
    x0, y0 = min(p[0] for p in allpts), min(p[1] for p in allpts)
    x1, y1 = max(p[0] for p in allpts), max(p[1] for p in allpts)
    mv = lambda ops: [(o[0],) + tuple((q[0] - x0, q[1] - y0) for q in o[1:]) for o in ops]
    return mv(main), mv(bridges), [mv(d) for d in dots], x1 - x0, y1 - y0

INK, PAPER = "#1a2226", "#fef5e8"

def write_favicon(mark16):
    """porter-favicon.svg: the two-colour porter-mark-16 with fixed colours for a browser tab.
    Outside a page currentColor is black, which vanishes on a dark tab bar, so the letters take
    ink by default and paper under a dark system theme; the bridges stay the accent in both.
    Derived from the porter-mark-16 text, so the shape cannot drift from it."""
    name = "porter-favicon.svg"
    text = mark16.replace(' fill="currentColor">', '>', 1)
    text = text.replace("<!-- Porter mark P[:]: ", "<!-- Porter favicon P[:], porter-mark-16 with fixed colours: ", 1)
    text = text.replace("  <title>Porter</title>\n",
                        "  <title>Porter</title>\n  <style>.porter-letters{fill:%s}"
                        "@media (prefers-color-scheme: dark){.porter-letters{fill:%s}}</style>\n" % (INK, PAPER), 1)
    text = text.replace('style="fill:var(--porter-accent, %s)"' % ACCENT, 'fill="%s"' % ACCENT, 1)
    text = text.replace('<path fill-rule="evenodd"', '<path class="porter-letters" fill-rule="evenodd"', 1)
    for want in ("@media (prefers-color-scheme: dark)", 'fill="%s"' % ACCENT, 'class="porter-letters"'):
        if want not in text or "currentColor" in text or "var(" in text:
            raise SystemExit(f"{name}: porter-mark-16 changed shape, the favicon rewrite did not apply ({want})")
    check_no_gaps(name, text)
    open(os.path.join(BRAND, name), "w").write(text)
    return text

def brand_main():
    out = {}
    # two-colour: bridges reach half a stroke under each bracket end (hidden by it);
    # one-colour: bridges end exactly at the bracket ends, in the same path (no overlap)
    ov = lambda mono: (lambda go: 0.0) if mono else (lambda go: go.S / 2)
    for weight in (400,):
        for mono in (False, True):
            m, b, d = build_word(weight, ov(mono))
            mm, bb, dd, W, H = normalise(m, b, d, True)
            name = f"porter-wordmark{'-mono' if mono else ''}.svg"
            t, s = write_final(name, f"Porter wordmark: Orbitron v2.001 wght {weight}, O = [:] with bridges; build_brand.py",
                               W, H, mm, bb, dd, mono, pad=8)
            out[name] = dict(svg=t, W=W, H=H, S=G(weight, "O").S * s)
    for weight, suffix, kw in ((400, "", {}), (600, "-16", dict(dot_k=1.25, even=True))):
        for mono in (False, True):
            m, b, d = build_short(weight, ov(mono), **kw)
            mm, bb, dd, W, H = normalise(m, b, d, True)
            name = f"porter-mark{suffix}{'-mono' if mono else ''}.svg"
            t, s = write_final(name, f"Porter mark P[:]: Orbitron v2.001 wght {weight}, natural proportions centred in a square; build_brand.py",
                               W, H, mm, bb, dd, mono, box=64, fill=60)
            out[name] = dict(svg=t, W=W, H=H, S=G(weight, "O").S * s)
    # The O of the wordmark alone, "[:]" with its bridges: the panel's activity icon (10 px), so weight 600 with even
    # dots, as the 16 px mark, for a stroke that holds at that size
    go = G(600, "O")
    ox0, _, ox1, oh = bbox(glyph(600, "O"))
    for mono in (False,):
        m, b, d, _ = oblock_final(go, ox0, ox1 - ox0, oh, ov(mono)(go), dot_k=1.25, even=True)
        mm, bb, dd, W, H = normalise(m, b, d, True)
        name = "porter-glyph-colon.svg"
        t, s = write_final(name, "Porter glyph [:]: the O of the wordmark, Orbitron v2.001 wght 600, centred in a square; build_brand.py",
                           W, H, mm, bb, dd, mono, box=64, fill=64)
        out[name] = dict(svg=t, W=W, H=H, S=go.S * s)
    out["porter-favicon.svg"] = dict(out["porter-mark-16.svg"], svg=write_favicon(out["porter-mark-16.svg"]["svg"]))
    json.dump(out, open(OUTJSON, "w"), ensure_ascii=False)
    for k, v in out.items():
        print(k, "ratio", round(v["W"] / v["H"], 3), "stroke at 16 px", round(v["S"] / 4, 2), "px, no gaps")

brand_main()
