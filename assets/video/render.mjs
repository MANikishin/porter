// Renders the README video from scene.html: every frame is taken after pausing all animations at n / 30 s, so a render
// is the same every time and drops no frame. Needs ffmpeg on PATH and out/panel-*.png from capture-panel.mjs.
//   node assets/video/render.mjs                    all 900 frames, then out/porter.mp4, out/porter.gif, out/porter-poster.png
//   node assets/video/render.mjs --at 2.6,3.8,6     a contact sheet of those moments: out/sheet.png
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, rmSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { chromium } from 'playwright'

const here = dirname(fileURLToPath(import.meta.url))
const out = join(here, 'out')
export const FPS = 30, SECONDS = 30, FRAMES = FPS * SECONDS
const POSTER_AT = 19.0 // scene 7: the panel with the booked demo stand marked NEW, the DEMO window above the blog

if (!['A', 'B', 'C', 'D'].every((s) => existsSync(join(out, `panel-${s}.png`)))) throw new Error('out/panel-A..D.png are missing: run capture-panel.mjs first')
const at = process.argv.includes('--at') ? process.argv[process.argv.indexOf('--at') + 1].split(',').map(Number) : null

const ff = (...args) => execFileSync('ffmpeg', ['-loglevel', 'error', '-y', ...args], { stdio: 'inherit' })

const browser = await chromium.launch()
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } })
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()))
  await page.goto(pathToFileURL(join(here, 'scene.html')).href)
  await page.evaluate(() => window.SCENE_READY)
  const fonts = await page.evaluate(() => ['400 16px Inter', '600 16px Inter', '700 32px Inter', '400 11px "JetBrains Mono"', '600 17px "JetBrains Mono"'].map((f) => document.fonts.check(f)))
  if (fonts.includes(false) || errors.length) throw new Error(`scene not ready: fonts ${fonts}, errors ${errors.join('; ')}`)
  const stage = page.locator('#stage')
  const shot = async (seconds, file) => { await page.evaluate((s) => window.seek(s), seconds); await stage.screenshot({ path: file }) }

  if (at) {
    const dir = join(out, 'sheet'); rmSync(dir, { recursive: true, force: true }); mkdirSync(dir, { recursive: true })
    for (const [i, s] of at.entries()) await shot(s, join(dir, `s${String(i).padStart(2, '0')}.png`))
    const cols = Math.min(3, at.length), rows = Math.ceil(at.length / cols)
    ff('-framerate', '1', '-i', join(dir, 's%02d.png'), '-vf', `scale=640:-1,tile=${cols}x${rows}:padding=8:color=white`, '-frames:v', '1', join(out, 'sheet.png'))
    console.log('contact sheet:', join(out, 'sheet.png'))
  } else {
    const dir = join(out, 'frames'); rmSync(dir, { recursive: true, force: true }); mkdirSync(dir, { recursive: true })
    for (let n = 0; n < FRAMES; n++) await shot(n / FPS, join(dir, `f${String(n).padStart(4, '0')}.png`))
    const frames = join(dir, 'f%04d.png')
    ff('-framerate', String(FPS), '-i', frames, '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-crf', '20', '-preset', 'slow', '-movflags', '+faststart', join(out, 'porter.mp4'))
    ff('-framerate', String(FPS), '-i', frames, '-vf', 'fps=15,scale=800:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=128:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4', join(out, 'porter.gif'))
    await shot(POSTER_AT, join(out, 'porter-poster.png'))
    console.log('rendered:', ['porter.mp4', 'porter.gif', 'porter-poster.png'].map((f) => join(out, f)).join(', '))
  }
} finally {
  await browser.close()
}
