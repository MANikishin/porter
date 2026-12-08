# README video

A 30 s silent loop for the top of the repository's README: three robot agents fight over port 3000; the PORTER wordmark turns into the Porter window, which shows the whole machine; every project moves to its own ports; an agent books a demo stand, starts it and releases it, and each step shows up in the real panel. Design and storyboard: [docs/superpowers/specs/2026-12-07-readme-video-design.md](../../docs/superpowers/specs/2026-12-07-readme-video-design.md).

Everything is drawn in SVG and animated with Web Animations keyframes written in seconds (the robots' blink and bob are CSS animations). The rendered files are not committed: they go to `out/`, which git ignores.

## Files

| File | What it is |
|---|---|
| `lib.js` | The drawing kit: robots with six faces, project windows, docks and blocks of ports, bubbles, captions, the wordmark from `assets/brand/porter-wordmark.svg` |
| `scene.html` | The film: one 1280 × 720 stage and one 30 s timeline. Open it in a browser to watch it loop |
| `registry.yaml` | The made-up registry the capture daemon reads (`shop-app` with web, api and db; `blog`; `crm-bot`) |
| `capture-panel.mjs` | Screenshots of the real panel in the four states the film shows (A–D), on made-up data |
| `render.mjs` | Renders the frames and encodes the MP4, the GIF and the poster |
| `check.mjs` | Checks a render: 900 frames, 30.0 s, 1280 × 720, 30 fps, sizes, no path, user name or registry project id of the rendering machine (the ids are read from `porter list` at check time) |

## Re-render

You need Node 22.18+ with the repository's dependencies (`npm ci`; Playwright's Chromium: `npx playwright install chromium`), ffmpeg, and a `porter` built with the panel (`npm --prefix web ci && npm --prefix web run build && PORTER_REQUIRE_UI=1 cargo build --release --locked -p porter`).

1. **Panel frames.** Book a port, capture, release:

   ```sh
   porter book porter readme-video --ports 1 --json        # use the port it prints
   PORT=<port> node assets/video/capture-panel.mjs          # writes out/panel-A.png … out/panel-D.png, out/panel.js
   porter release porter readme-video
   ```

   The script runs `target/release/porter daemon run` on that port with its own `PORTER_HOME` and a copy of `registry.yaml`, swaps the panel's event stream for a made-up snapshot (as `tests/e2e/stand.ts` does), and stops the daemon when it is done. Nothing of your machine is drawn, and no button is ever clicked.

2. **Render and check:**

   ```sh
   node assets/video/render.mjs     # out/porter.mp4, out/porter.gif, out/porter-poster.png
   node assets/video/check.mjs
   ```

   `node assets/video/render.mjs --at 2.6,11.3,19.0` writes a contact sheet of those moments to `out/sheet.png` instead: the quick way to look at a change.

Each frame is taken after pausing every animation at `n / 30` s (`window.seek` in `scene.html`), so a render gives the same frames every time and drops none. The scene needs no server: it is opened as a file.

## Into the README

GitHub plays an MP4 inline only from a `user-attachments` link, which the web editor makes when the file is dragged into it; there is no API for it. Edit `README.md` on github.com, drag `out/porter.mp4` under the title, and commit: the editor inserts the link on its own line. The GIF and the poster can be attached to a release and linked as images.

## Changing the film

Timings live in `animate()` of `scene.html`, in seconds: `tl(element, [[t, css], …])` is one animation over the whole loop, `vis` shows an element during spans, `path` moves a robot through stands and hops, `faces` switches its face. Keep a caption at least 2.5 s on screen, and keep both ends of the loop cream (`#fade`), so the seam does not show.
