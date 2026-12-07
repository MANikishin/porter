# README video Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A 30 s silent loop for the top of the README (MP4, GIF, PNG poster), rendered from sources in `assets/video/`.

**Architecture:** One SVG stage (`scene.html`) drawn by a drawing kit (`lib.js`) and animated by CSS keyframes on one 30 s timeline. `render.mjs` opens it as a file in Playwright, pauses every animation at `n / 30` s, screenshots each frame and encodes with ffmpeg. The panel in scene 7 is screenshots of the real panel, taken by `capture-panel.mjs` from a daemon on a booked port with a made-up registry and a stand-in event stream.

**Tech Stack:** SVG, CSS animations, Playwright 1.63.0 (already in the root `package.json`), ffmpeg, Porter's own daemon.

**Spec:** [docs/superpowers/specs/2026-12-07-readme-video-design.md](../specs/2026-12-07-readme-video-design.md)

## Global Constraints

- Stage 1280 × 720, 30 fps, 30 s = 900 frames, loops (frame 899 leads into frame 0).
- On-screen text in English; captions: ink `#1a2226` plate, cream text, Inter 700 32 px, key word `#f99d1b`, slide-in 24 px / 0.25 s, ≥ 2.5 s on screen.
- Wordmark: `assets/brand/porter-wordmark.svg` paths unchanged; palette #335 and `web/src/index.css` tokens only.
- No personal data: made-up names `shop-app`, `blog`, `crm-bot`, paths under `/Users/dev/`; no real registry, `lsof` or `ps`.
- Ports: the scene needs none; the capture daemon runs on a port from `porter book` and is released after; never 7720.
- Outputs go to `assets/video/out/` (git-ignored); never commit MP4, GIF, frames.
- MP4 < 5 MB, GIF < 10 MB.

## Review Focus

- Fonts not loaded at the first frame → frames drawn in a fallback face: `render.mjs` waits for `document.fonts.ready` and checks `document.fonts.check('700 32px Inter')`.
- A caption plate sized before its font loaded → too narrow: plates are fitted after fonts are ready.
- The capture daemon left running or the port left booked after a failed capture: `capture-panel.mjs` stops it in `finally`, the release is a step.
- The stop button clicked during capture would send a real stop to the daemon: the script only hovers.
- A loop seam: frame 899 and frame 0 must both be the dark-to-cream fade, checked by eye on the contact sheet.

---

### Task 1: Drawing kit and an empty stage

**Files:**
- Create: `assets/video/lib.js` (from the storyboard artifact: `robot`, `at`, `win`, `shop`, `blog`, `crm`, `dock`, `block`, `bubble`, `term`, `cap`, `fitCaptions`, `WORDMARK`, `C`, `AG`)
- Create: `assets/video/scene.html` (loads `lib.js`, an `<svg id="stage" viewBox="0 0 1280 720">`)
- Create: `assets/video/.gitignore` (`out/`)

**Interfaces:**
- Produces: globals of `lib.js` as above; `scene.html` exposes `window.SCENE_READY: Promise<void>` resolved after fonts load and captions are fitted.

- [ ] Copy the kit from the storyboard; add `bubble` and `term` ids as an optional last argument.
- [ ] Open `scene.html` with `file://` in Playwright, await `SCENE_READY`, screenshot: expected the scene-1 layout drawn, no console errors.
- [ ] Commit.

### Task 2: Real panel frames

**Files:**
- Create: `assets/video/registry.yaml` (v2: projects `shop-app` 7600, `blog` 7610, `crm-bot` 7620, paths `/Users/dev/…`)
- Create: `assets/video/capture-panel.mjs`

**Interfaces:**
- Produces: `out/panel-a.png` (with a process outside the registry on 3000), `out/panel-b.png` (without it), both 320 × 560 CSS px at ratio 2; `out/panel.json` `{ stop: { x, y, w, h } }` in CSS px of the panel.

- [ ] `porter book`/env: run with `PORT=<booked> node assets/video/capture-panel.mjs`; the script starts `porter daemon run` with `PORTER_PORT`, `PORTER_HOME` = a temp dir, `PORTER_REGISTRY` = a temp copy of `registry.yaml`, waits for `/api/snapshot`, injects a stand-in `EventSource` (as `tests/e2e/stand.ts`), expands every group, screenshots both states, kills the daemon in `finally`.
- [ ] Check: `porter check assets/video/registry.yaml` exits 0; both PNGs exist; the panel shows `shop-app`, `blog`, `crm-bot`, `demo stand`, the stray row; nothing from the real machine.
- [ ] Release the booked port; commit.

### Task 3: Timeline, scenes 1–3 (0:00–0:08)

**Files:** Modify `assets/video/scene.html`

- [ ] Keyframes on one 30 s timeline (1 s = 3.333 %): robots enter, robot 1 to `:3000` at 2.4 s, robot 2 bump at 3.6 s with stars and X eyes, blog error plate shaking, robot 3 tiptoes to `:3001` from 5.0 s, sad robot 2 with question marks from 5.6 s; captions 1–3 per the spec table.
- [ ] Contact sheet at 0.5, 2.6, 3.8, 4.6, 6.0, 7.5 s matches storyboard frames 1–3.
- [ ] Commit.

### Task 4: Scenes 4–6 (0:08–0:17)

- [ ] Windows dim, wordmark drops (bounce) and its bridges flash, wow eyes, docks → blocks, robots hop into blocks, URLs switch to 7600/7610/7620, windows come alive; terminal card types `$ porter book blog demo --ports 1` then `booked demo: 7612`, 7612 lights, DEMO window pops; captions 4–6.
- [ ] Contact sheet at 8.5, 9.8, 12, 14, 16.5 s matches storyboard frames 4–6. Commit.

### Task 5: Scenes 7–9 and the loop (0:17–0:30)

- [ ] World scales to 0.66 left, `panel-a.png` slides in from the right, the cursor moves to `panel.json`'s stop, the button highlights, cross-fade to `panel-b.png`; world back; release card, DEMO folds into the archive box, 7612 goes dark; dark end card with jumping robots and URL; fade from 29.5 s to the cream of frame 0.
- [ ] Contact sheet at 18, 21, 22.5, 24.5, 27.5, 29.9 s matches frames 7–9. Commit.

### Task 6: Render, encode, check, README

**Files:**
- Create: `assets/video/render.mjs` (`node assets/video/render.mjs [--from S --to S]`): frames to `out/frames/f%04d.png`, then MP4, GIF, poster
- Create: `assets/video/check.mjs`: asserts 900 frames; `ffprobe` duration 30.0 ± 0.05 s, 1280 × 720, 30 fps; MP4 < 5 MB; GIF < 10 MB; sources contain no `/Users/` other than `/Users/dev/` and none of the author's project names
- Create: `assets/video/README.md`

- [ ] ffmpeg: `-framerate 30 -i f%04d.png -c:v libx264 -pix_fmt yuv420p -crf 20 -preset slow -movflags +faststart porter.mp4`; GIF: `fps=15,scale=800:-1:flags=lanczos,palettegen=max_colors=128` then `paletteuse=dither=bayer`; poster: frame at 19.5 s.
- [ ] Run `node assets/video/check.mjs`: exit 0.
- [ ] README: what it is, requirements (Node 22.18+, ffmpeg, Rust and the built panel for the capture), the three commands, where the outputs go and how the MP4 gets into the README.
- [ ] Commit; update the board.
