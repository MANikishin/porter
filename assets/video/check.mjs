// Checks a render of the README video: frame count, duration, size and frame rate, file sizes, and that the sources
// carry no path or user name of the machine that rendered them. Exits 1 with the list of failures.
//   node assets/video/check.mjs
import { execFileSync } from 'node:child_process'
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs'
import { homedir, userInfo } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const out = join(here, 'out')
const MB = 1024 * 1024
const fails = []
const expect = (ok, what) => { if (!ok) fails.push(what); console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`) }

const frames = existsSync(join(out, 'frames')) ? readdirSync(join(out, 'frames')).filter((f) => /^f\d{4}\.png$/.test(f)).length : 0
expect(frames === 900, `900 frames (found ${frames})`)

const mp4 = join(out, 'porter.mp4'), gif = join(out, 'porter.gif'), poster = join(out, 'porter-poster.png')
for (const f of [mp4, gif, poster]) expect(existsSync(f), `${f.slice(out.length + 1)} exists`)
if (existsSync(mp4)) {
  const p = JSON.parse(execFileSync('ffprobe', ['-v', 'error', '-select_streams', 'v:0', '-show_entries', 'stream=width,height,r_frame_rate,pix_fmt:format=duration', '-of', 'json', mp4]))
  const s = p.streams[0], d = Number(p.format.duration)
  expect(s.width === 1280 && s.height === 720, `MP4 is 1280 x 720 (${s.width} x ${s.height})`)
  expect(s.r_frame_rate === '30/1', `MP4 is 30 fps (${s.r_frame_rate})`)
  expect(s.pix_fmt === 'yuv420p', `MP4 is yuv420p, plays everywhere (${s.pix_fmt})`)
  expect(Math.abs(d - 30) <= 0.05, `MP4 lasts 30.0 s (${d})`)
  expect(statSync(mp4).size < 5 * MB, `MP4 under 5 MB (${(statSync(mp4).size / MB).toFixed(2)} MB)`)
}
if (existsSync(gif)) expect(statSync(gif).size < 10 * MB, `GIF under 10 MB (${(statSync(gif).size / MB).toFixed(2)} MB)`)

// No trace of the rendering machine in the committed sources: its home folder, its user name, or any /Users/ path but
// the made-up /Users/dev/; and no id of a project in this machine's registry, read at check time so that the ids never
// land in the repository ("porter" itself and the video's made-up projects are allowed)
const escape = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
const user = new RegExp(`\\b${escape(userInfo().username)}\\b`) // case-sensitive: the public GitHub owner in the end card differs in case
const ALLOWED = new Set(['porter', 'shop-app', 'blog', 'crm-bot', 'dev'])
let projects = []
try {
  projects = JSON.parse(execFileSync('porter', ['list', '--json'], { stdio: ['ignore', 'pipe', 'ignore'] })).projects.map((p) => p.id).filter((id) => !ALLOWED.has(id))
} catch { console.log('note: no porter registry on this machine, project ids not checked') }
const sources = readdirSync(here).filter((f) => statSync(join(here, f)).isFile())
for (const f of sources) {
  const text = readFileSync(join(here, f), 'utf8')
  const paths = [...text.matchAll(/\/Users\/([\w.-]+)/g)].map((m) => m[1]).filter((u) => u !== 'dev')
  const named = projects.filter((id) => new RegExp(`(^|[^\\w-])${escape(id)}($|[^\\w-])`, 'i').test(text))
  expect(!text.includes(homedir()) && !(ALLOWED.has(userInfo().username) ? false : user.test(text)) && paths.length === 0 && named.length === 0,
    `${f}: no path, user name or project of this machine${named.length ? ` (${named.length} project id(s) found)` : ''}`)
}

if (fails.length) { console.error(`\n${fails.length} check(s) failed`); process.exit(1) }
console.log('\nall checks passed')
