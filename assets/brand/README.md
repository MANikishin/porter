# Porter brand files

The Porter identity is a wordmark: PORTER in Orbitron caps, where the O is "[:]" (the colon
before a port number between brackets) closed top and bottom by red bridges. The short mark
P[:] is used for the favicon and app icons. Approved by the author on 2026-12-04 after nine
rounds of candidates (`variants/`, kept for history).

## Files

| File | Use |
| --- | --- |
| `porter-wordmark.svg` | the wordmark, two colours: letters in `currentColor`, bridges in the accent layer |
| `porter-wordmark-mono.svg` | the wordmark in one colour (bridges in `currentColor`); also for the accent plate `#82241f` |
| `porter-mark.svg` | P[:] in its natural proportion (2.1 : 1), fitted to the width of a 64 x 64 viewBox and centred by its bounding box; two colours |
| `porter-mark-mono.svg` | the same in one colour |
| `porter-mark-16.svg` | P[:] at weight 600 for 16-24 px (favicon, browser tab, tray): stroke 1.2 px at 16 px instead of 0.8 px; dots 1.25 S with an equal gap around each |
| `porter-mark-16-mono.svg` | the same in one colour |
| `porter-favicon.svg` | the favicon and the panel's manifest icon: `porter-mark-16.svg` with fixed colours, since `currentColor` is black outside a page. Letters `#1a2226`, or `#fef5e8` under `@media (prefers-color-scheme: dark)` in the file's own `<style>`; bridges `#82241f` in both themes (author, 2026-12-05). Limitation: Safari is known not to apply a media query inside an SVG favicon (not measured on our machines), so there the letters stay `#1a2226` whatever the theme |
| `porter-glyph-colon.svg` | the O of the wordmark alone, "[:]" with its bridges, at weight 600 with even dots (as `porter-mark-16.svg`) in a 64 x 64 viewBox; two colours. Not used by the panel since 2026-12-05: the activity header took the groups' chevron (author); the file and its build in `build_brand.py` stay for a later use |
| `legacy/porter-mark.svg`, `legacy/porter-mark-currentcolor.svg` | the previous mug mark, kept, not in use |
| `build_brand.py` | regenerates the eight files above and checks them; the favicon is derived from the text of `porter-mark-16.svg` |

All files: `role="img"`, `aria-label="Porter"`, no strokes, no masks, `fill="currentColor"` (except `porter-favicon.svg`, whose colours are fixed).
The wordmark's viewBox follows the word (cap height 48 of 64, 8 units of padding).

## Colours

The bridges are a separate path:

```svg
<path class="porter-accent" style="fill:var(--porter-accent, #82241f)" d="..."/>
```

| Surface | File | Letters | Bridges |
| --- | --- | --- | --- |
| light `#fef5e8` | two-colour | ink `#1a2226` | `#82241f` |
| dark `#28353b` | two-colour | `#fef5e8` | `#82241f` (author's decision 2026-12-04: "visible, looks more expensive"; a lighter `#cf6355` for dark surfaces was proposed and rejected by the author on 2026-12-04) |
| accent `#82241f` | `-mono` | `#fef5e8` | same as letters |
| one colour only | `-mono` | any | same as letters |

A page can recolour the bridges with the CSS variable `--porter-accent`; a file used as an
image keeps `#82241f`.

## Font and licence

- Orbitron v2.001, variable font `ofl/orbitron/Orbitron[wght].ttf` from
  `github.com/google/fonts`, SIL Open Font License 1.1, copyright The Orbitron Project
  Authors. SHA-256 of the file used:
  `f42db2dd16e642258e35782916eceb1dcdbea06fb958d77ad71dc5963587e8fd`.
- Weight 400 for the wordmark and `porter-mark`, 600 for `porter-mark-16` and `porter-glyph-colon`.
- The font file is not committed. The SVGs hold outlines converted to paths, which the OFL
  permits; the font's reserved name is not used for anything we distribute.

## How the files are built

`build_brand.py` (Python 3, fontTools 4.69.1, skia-pathops 0.9.2):

1. Instantiates Orbitron at the weight and merges overlapping contours with
   `fontTools.ttLib.removeOverlaps`. Orbitron's R has its leg as a separate contour lying
   over the bowl; filled even-odd, the overlap would show as a thin gap.
2. Places P, R, T, E, R by Orbitron's advance widths. Shaping "PORTER" and "PO" with
   HarfBuzz (checked once by hand, uharfbuzz) gives the plain advances: the font has no
   kerning for these pairs.
3. Replaces the O with "[:]" in the O's own bounding box. Every curve comes from the glyph
   O: outer corners copy its outer corner (R), inner corners of the brackets and the dots'
   corners copy its counter corner (r), bars have its stroke S, bar ends are cut square.
   Dots are 1.5 S at 28 % and 71.5 % of the height (weight 400); at weight 600 they are
   1.25 S with an equal gap to the brackets, the bridges and each other. The straight part
   of each bracket arm equals the bracket-to-dot gap, solved so the block fits the O.
4. Bridges are S thick. In two-colour files they reach half a stroke under each bracket end
   and are drawn first, so no background shows between red and light; in one-colour files
   they end exactly at the bracket ends, in the same path, so no seam either.
5. Checks every path before writing: its area filled even-odd must equal its area filled
   non-zero (skia-pathops). Overlapping subpaths, which even-odd turns into gaps, fail the
   build. The check rejects the round-9 candidate wordmark, which still had the R gap.

Run:

```sh
python -m venv .venv && .venv/bin/pip install fonttools skia-pathops
.venv/bin/python assets/brand/build_brand.py path/to/Orbitron[wght].ttf . /tmp/porter-brand.json
```
