# Round 8: "8[:]" without the double row

Brand asset candidates, not in use. Same style as round 7 after "square bbox" (commit
9063675): Orbitron v2.001 (`ofl/orbitron/Orbitron[wght].ttf` from `github.com/google/fonts`,
SHA-256 `f42db2dd16e642258e35782916eceb1dcdbea06fb958d77ad71dc5963587e8fd`), weight 400
(700 for `line-bold`), brackets and dots built from the 8's own curves (outer corner R,
counter corner r, stroke S), every mark centred by its bounding box, which is square.

## Changing proportions without distorting the font

`build_r8.py` (the round-7 helpers plus the round-8 part, fontTools 4.69.1) never scales the
glyph unevenly. It cuts the outline of the 8:

- at the middle height of each counter: only vertical straight segments cross there;
- at the vertical centre line: only the horizontal bars cross there.

Everything beyond a cut moves as a whole, so only straight segments get longer or shorter.
The corner curves (R, r), the stroke S and the waist of the 8 stay exactly Orbitron's.

## Files

| File | What | Width / height of the bbox |
| --- | --- | --- |
| `porter-mark-line-tall.svg` | one row "8[:]": verticals lengthened until the row is square; Orbitron widths untouched | 1.000 |
| `porter-mark-line-narrow.svg` | one row: bars shortened (8 width 727 to 560), then verticals lengthened | 1.000 |
| `porter-mark-line-bold.svg` | one row at weight 700, verticals lengthened | 1.000 |
| `porter-mark-eight-dot.svg` | one 8 filling the square (verticals +6 units of 727), a 1.5 S dot in each counter | 1.000 |
| `porter-mark-eight-dot-lg.svg` | the same with 2 S dots | 1.000 |
| `porter-mark-eight-round.svg` | round 2 S dots | 1.000 |
| `porter-mark-eight-duo.svg` | 2 S dots in an accent layer, `class="porter-accent"`, `fill: var(--porter-accent, #82241f)` | 1.000 |
| `porter-mark-eight-bar.svg` | dots inset by S from every counter wall: they become bars | 1.000 |

In the one-row variants the "[:]" block is as wide as the 8: the dot is 1.5 S, the straight
part of each arm equals the bracket-to-dot gap, solved from 2 (R + x) + 2 x + 1.5 S = w8.
The gap between the 8 and the bracket is 1.5 S.

Run: `python build_r8.py Orbitron[wght].ttf <repo> <out.json>`.
