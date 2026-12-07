# README video — design

**Status:** storyboard v2 approved by the author on 2026-12-07.

## 1. Intent

The README is the first thing a visitor sees, and Porter's audience — vibecoders, people who build with AI agents without a programming background — should recognise their own problem in the first seconds and see that Porter removes it. A short silent loop at the top of the README tells the story without reading: three agents fight over port 3000, Porter gives every project its own ports, an agent books a port for a demo stand, the panel shows the whole machine, the stand is released.

## 2. Goals, non-goals, anti-goals

**Goals**

1. A loop of about 30 s that plays inline at the top of the GitHub README, silent, with the meaning carried by on-screen captions in English.
2. The first 8 s show the pain: three agents, one port 3000, "port 3000 is already in use", nobody knows who took it.
3. The rest shows Porter as it is: the registry's blocks of ports, `porter book`, the real panel, `porter release`.
4. A render that anyone can repeat from the repository and that gives the same frames every time.

**Non-goals**

- Sound, voice-over, a Russian version.
- A long product tour or a tutorial.
- A mascot for Porter (rejected by the author: no new brand element).

**Anti-goals** (it fails even if it plays)

- Personal data in a frame: a real registry, real project names, real `lsof` or `ps` output, the author's daemon on 7720.
- A redrawn or restyled logo, or colours outside the brand.
- A caption a viewer misses (storyboard v1 had small captions on the background; the author noticed one only on the third viewing).
- The video file committed to git.

## 3. Constraints

- **GitHub.** A README plays an MP4 inline only from a `user-attachments` URL, which is made by dragging the file into GitHub's web editor; there is no API for it. The author uploads the MP4. Free-plan video uploads are limited to 10 MB; the target is under 5 MB.
- **Brand.** The wordmark `assets/brand/porter-wordmark.svg` as it is; the Wada Sanzo #335 palette (`#82241f`, `#f99d1b`, `#4f4086`, `#34454c`) and the panel tokens of `web/src/index.css`; Inter and JetBrains Mono, as in the panel.
- **Ports.** The scene is opened as a file and needs no server. The daemon that serves the real panel for capture runs on a port booked through Porter, with its own `PORTER_HOME` and a made-up registry; 7720 is never touched.
- **Repository.** The source lives in `assets/video/`, outside the TypeScript, vitest and docs-audit scopes; the rendered files go to a GitHub release asset or the author's upload, not to git.

## 4. Approaches

| Approach | Trade-off | Verdict |
|---|---|---|
| **SVG scene + CSS keyframes, rendered frame by frame with Playwright, encoded with ffmpeg** (built with Web Animations keyframes, see the log) | Light: no new dependency (Playwright is already pinned, ffmpeg is a system tool). Deterministic: every CSS and Web Animations animation is in `document.getAnimations()`, so each frame is taken after pausing all of them at `n / 30` s | **Chosen** |
| Remotion | React-native and well suited, but tens of dependencies and a renderer for one 30 s loop | Rejected |
| Screen recording (Playwright `recordVideo`) | Simplest, but drops frames under load and is not repeatable | Rejected |
| Generated raster illustrations | Richer look, but outside the repository's sources and hard to keep on brand | Kept as a fallback; the SVG spike was good enough (author, 2026-12-07) |

## 5. The film

1280 × 720, 30 fps, about 30 s, a loop.

| # | Time | Scene | Caption |
|---|---|---|---|
| 1 | 0:00–0:02 | Three robots under three project windows (a shop, a blog, a support bot), all "not running"; loose docks `:8000 :3000 :3001 :5173` | Three agents. Three projects. |
| 2 | 0:02–0:05 | Robot 1 hops onto `:3000`, the shop comes alive, it waves. Robot 2 hops onto the same dock, bumps, falls back (stars, X eyes); the blog window shows "Error: port 3000 is already in use" and shakes | One port **3000**. |
| 3 | 0:05–0:08 | Robot 3 tiptoes to `:3001` ("psst…"), the support bot comes alive. Robot 2 sits sad under two question marks | Who took **:3000**? Is it safe to kill? |
| 4 | 0:08–0:10 | The PORTER wordmark drops in with a bounce, the bridges flash; the robots look up (wow eyes); the loose docks slide into three coloured blocks | **Porter**: one registry for every port. |
| 5 | 0:10–0:13 | Each robot hops into its own block (7600, 7610, 7620); all three sites run; the robots are happy | Every project gets **its own ports**. |
| 6 | 0:13–0:17 | Robot 2 holds up a terminal card: `$ porter book blog demo --ports 1` typed, answer `booked demo: 7612`; 7612 lights in the blog block; a small DEMO window pops up | Agents **book** a port. No guessing. |
| 7 | 0:17–0:23 | The world shrinks to the left; the real 320 px panel slides in from the right: the three projects, the demo stand, a process outside the registry on 3000. The cursor goes to its stop button; the row goes away | See every port. **Start, stop, logs** in one place. |
| 8 | 0:23–0:26 | Robot 2: `$ porter release blog demo` → `released demo into the archive (ports 7612)`; the DEMO window folds into an archive box; 7612 goes dark | Done? **Release** it. Nothing left running. |
| 9 | 0:26–0:30 | Dark end card: the wordmark in cream, "Ports for every project and every agent.", "macOS · Linux · Windows — one binary, MIT", three robots jumping with arms up, `github.com/MANikishin/porter`; fade to frame 1 | — |

The terminal answers are the CLI's own strings (`booked`, `released` in `crates/porter/src/strings.rs`).

### Characters and props

- **Robots** (agents): a screen-head with eyes on the screen, a plug instead of an antenna, a cream body, short legs; heads in orange `#f99d1b`, lilac `#7b6bc0` and slate blue `#6f8f9c`. Six faces: normal (blinking), happy (arcs and blush), bonk (X), sad (worried brows and a drop), sneaky (narrow), wow (round). Idle: a 4 px bob. Original design, not modelled on any film robot.
- **Project windows**: a browser frame with the URL; a shop "MUG & CO", a blog "Tiny Kitchen", a support bot chat. A "not running" cover; an error plate.
- **Docks** stand for ports: a slate rail with the port number. After Porter: one rail per project with its colour and range.

### Captions

An ink `#1a2226` plate with cream text, Inter 700, 32 px, the key word in orange; it slides up 24 px in 0.25 s and stays at least 2.5 s. The question of scene 3 is also told by the question marks above robot 2.

## 6. Pipeline

1. **Panel frames.** Build the panel and the binary from the branch, book a port with `porter book`, run `porter daemon run` with `PORTER_PORT` on that port, `PORTER_HOME` in a temp folder and a made-up registry of `shop-app`, `blog`, `crm-bot`. A Playwright script replaces `EventSource` with a stand-in stream (as `tests/e2e/stand.ts` does) and screenshots the panel, 320 × 284 CSS px (its content; the rest is empty), at device pixel ratio 2 in two states: with the process outside the registry, and without it. The stop button is never clicked (it would call the daemon); its position goes to `out/panel.js` for the cursor (a script, not JSON: a page opened as a file cannot fetch). Release the port.
2. **Scene.** `assets/video/scene.html` draws everything with `assets/video/lib.js` and runs one 30 s timeline of Web Animations keyframes, written in seconds.
3. **Frames.** A Playwright script opens the scene as a file, waits for fonts, pauses every animation at `n / 30` s and screenshots the 1280 × 720 stage.
4. **Encode.** ffmpeg: MP4 H.264 (`yuv420p`, `+faststart`), GIF 800 px through a palette, a PNG poster from scene 7.

## 7. Key decisions log

| Decision | Choice |
|---|---|
| Where it is shown | Top of the GitHub README; vibecoders; English (author, 2026-12-07) |
| Formats | MP4 in the README, uploaded by the author; GIF as a fallback; PNG poster (author, 2026-12-07) |
| Opening | Three agents; the second gets "port 3000 is already in use" and nobody knows who took it (author, 2026-12-07) |
| Style | Characters instead of labelled boxes: robot agents and windows with pictures of the projects; replaces the sketches of storyboard v1 (author, 2026-12-07) |
| Porter on screen | The wordmark and the panel (variant A); a porter-robot mascot rejected to keep the brand as it is (author, 2026-12-07) |
| Captions | Ink plate, slide-in, orange key word; replaces small captions on the background, missed in v1 (author, 2026-12-07) |
| Strays on 3000 and 3001 | Porter moves the projects into their blocks; stopping a stray is shown in the panel, not as its own scene |
| Tooling | SVG + CSS keyframes, frame-by-frame Playwright, ffmpeg; Remotion rejected for its weight |
| Panel in frame | Real screenshots on made-up data; the stop button is not clicked during capture |
| Timeline | ~~CSS keyframes~~ → Web Animations keyframes written in seconds: one 30 s timeline in CSS percentages was unreadable; the render seeks both kinds alike (2026-12-07) |
| Personal-data check | `check.mjs` reads this machine's project ids from the registry at check time, so they are never written into the repository; `porter` and the video's made-up ids are allowed (2026-12-07, after review) |

## 8. Open questions

- Where the GIF and the poster are hosted until release v2.0.0 is published (a draft release's assets are not public).

## 9. Left to the builder

Exact keyframe timings inside each scene, easing, the cursor's path, the GIF's frame rate and palette size within the 10 MB limit.
