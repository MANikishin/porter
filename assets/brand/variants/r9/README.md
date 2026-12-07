# Round 9: the Porter wordmark and the short mark P[:]

The author's final direction (2026-12-04): a wordmark, not an emblem. These are the round-9
candidates; the approved final files, with the R gap fixed and the favicon in its natural
proportion, are in `assets/brand/` (see its README).

## Font

Orbitron v2.001 (`ofl/orbitron/Orbitron[wght].ttf` from `github.com/google/fonts`, SIL OFL
1.1, SHA-256 `f42db2dd16e642258e35782916eceb1dcdbea06fb958d77ad71dc5963587e8fd`).

- Weight 400 for the wordmark and the main short mark. The author's sketch has stroke to cap
  height of about 0.115; Orbitron 400 has 82 / 721 = 0.114, 500 already 0.15.
- Weight 600 for `porter-mark-p-16.svg` only.
- Letter positions are Orbitron's advance widths. HarfBuzz shaping of "PORTER" and "PO"
  returns the plain advances: the font has no kerning for these pairs.

The font file is not committed; only outlines converted to paths are.

## The O

The O is replaced by "[:]" built from Orbitron's own curves, as in round 7: the outer corner
(R) and the counter corner (r) are copied from the glyph "O", bars have its stroke S, bar
ends are cut square. The block fills exactly the bounding box of the O, so the rhythm of the
word does not change. Dots are 1.5 S squares with the r corner, at 28 % and 71.5 % of the
height (the heights of the 8's counters). The straight part of each arm equals the
bracket-to-dot gap, solved so the block fits the O's width.

The top and bottom bridges close the brackets into an O. They are the stroke S thick and run
from arm end to arm end, in their own path:

```svg
<path class="porter-accent" style="fill:var(--porter-accent, #82241f)" d="..."/>
```

A page sets `--porter-accent` to recolour them; a file used as an image keeps #82241f.

## Colours

| Surface | Use |
| --- | --- |
| light `#fef5e8` | two-colour file, bridges `#82241f` |
| dark `#28353b` | two-colour file, bridges `#82241f` (a lighter `#cf6355` for dark surfaces was proposed in this round and rejected by the author on 2026-12-04) |
| accent `#82241f` | `-mono` file |
| one colour only | `-mono` file: bridges in the mark's colour |

## Short mark P[:] in a square

P[:] is naturally 2.1 : 1. The square is reached as in round 8, without uneven scaling: the
outline is cut only where straight segments cross it (the middle of the P's bowl, the middle
of its leg, the vertical centre of the bowl), so R, r and S stay Orbitron's.

| File | Method | Stroke at 16 px |
| --- | --- | --- |
| `porter-mark-p.svg` (+ `-mono`) | main: horizontal bars of P and of the O block shortened by 150 font units, then verticals lengthened to a square | 0.94 px |
| `porter-mark-p-tall.svg` (+ `-mono`) | verticals lengthened only | 0.75 px |
| `porter-mark-p-16.svg` (+ `-mono`) | as the main one at weight 600, for 16-24 px (favicon, tab, tray) | 1.39 px |
| `porter-mark-p-natural.svg` | no stretch, for reference: not square | 0.75 px |

## Files

- `porter-wordmark.svg`, `porter-wordmark-mono.svg`: viewBox follows the word (6.5 : 1 plus
  padding), cap height 48 of 64.
- `porter-mark-p*.svg`: viewBox 0 0 64 64, the drawing 56 across, centred by its bounding box.
- `build_r9.py`: regenerates all of them with fontTools 4.69.1 (round-7 helpers plus the
  round-9 part). Run: `python build_r9.py Orbitron[wght].ttf <repo> <out.json>`.
