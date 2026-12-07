# Round 7: "8[:] / 8[:]" (port 8080, the colon in the zeros)

Brand asset candidates, not in use. The current mark stays until the author picks one.

## Source font

- Orbitron, Version 2.001, from Google Fonts: `ofl/orbitron/Orbitron[wght].ttf` in
  `github.com/google/fonts` (SIL Open Font License 1.1, The Orbitron Project Authors).
- SHA-256 of the file used: `f42db2dd16e642258e35782916eceb1dcdbea06fb958d77ad71dc5963587e8fd`.
- Weights: 400 (Regular, matches the author's sketch: stroke 82 of a 721-unit cap height)
  for the main mark and its variants, 600 for `8080-bold` and the small `colon` mark.

The font file is not committed; only outlines converted to paths are. OFL allows that.

## How the outlines were made

`build_r7.py` (fontTools 4.69.1):

1. Instantiates the variable font at the weight with `fontTools.varLib.instancer`.
2. Draws glyph "8" through a recording pen and splits TrueType quadratic runs into single
   quadratic segments: the 8 in every file is the glyph outline, unchanged except for scale
   and position.
3. Takes three numbers and two curves from the glyph itself: the stroke S (outer left edge
   to the counter's left edge), the outer corner curve (radius R) and the counter corner
   curve (radius r).
4. Builds the brackets from those: bar weight S, outer corners are copies of the 8's outer
   corner, inner corners copies of its counter corner, ends cut square like Orbitron's
   stroke ends, arm length R + S, height equal to the 8.
5. Colon dots are squares of 1.5 S with the counter corner on all four corners (circles in
   `8080-round`), centred on the heights of the 8's two counters.
6. The gap between the 8 and the bracket equals the gap between the rows: 1.5 S (S in
   `8080-tight`).
7. The whole 2x2 composition has a square bounding box. With equal row and 8-to-bracket
   gaps, that holds when the "[:]" block is 2h - w8 wide (h, w8: height and width of the 8).
   The straight part of each bracket arm and the bracket-to-dot gap are one length x, solved
   from 2 (R + x) + 2 x + 1.5 S = 2h - w8: x = 1.07 S at weight 400, 0.58 S at weight 600.
8. Scales the composition into a 64-unit box (56 units across) and centres it by its
   bounding box. It is not shifted by its mass centre: the 8s are heavier than the
   brackets, and a mass shift pushed the mark visibly right (author's review, 2026-12-04).

Run: `python build_r7.py Orbitron[wght].ttf <repo> <out.json> '<offsets json>'`.

## Files

| File | What |
| --- | --- |
| `porter-mark-8080.svg` | the author's sketch, clean: wght 400, gaps 1.5 S, square box |
| `porter-mark-8080-bold.svg` | wght 600 |
| `porter-mark-8080-tight.svg` | gaps equal to S |
| `porter-mark-8080-round.svg` | round colon dots |
| `porter-mark-8080-duo.svg` | colon dots in an accent layer, `class="porter-accent"`, `fill: var(--porter-accent, #82241f)` |
| `porter-mark-colon.svg`, `-colon-duo.svg` | the small mark for 16-24 px: "[:]" alone, wght 600 |
| `porter-lockup-8080-line.svg` | one row "8[:]8[:]" for the header, a wide lockup, not a square mark |
