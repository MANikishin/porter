// Screenshots of the real panel for the README video, in the four states the film shows (spec, section 5):
//   A  Porter has just appeared: every project stopped, the agents' own servers on 3000 and 3001 outside the registry
//   B  every project on its own ports: shop-app web 7600, api 7601, db 7602; blog 7610; crm-bot 7620
//   C  B + the blog's "demo stand" activity: 7612 demo stand running, 7613 slides stopped
//   D  C with the slides started
// Usage: PORT=<a port from `porter book`> node assets/video/capture-panel.mjs [path/to/porter]
// Starts `porter daemon run` on PORT with its own PORTER_HOME and a copy of registry.yaml, replaces the panel's event
// stream with a made-up snapshot (as tests/e2e/stand.ts does), so nothing of this machine is drawn, and writes
// out/panel-A.png ... out/panel-D.png and out/panel.js: the boxes of the rows the film points at, which the scene reads
// as window.PANEL (a page opened as a file cannot fetch JSON). No button is ever clicked: a click would reach the daemon.
import { spawn } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { chromium } from 'playwright'

const here = dirname(fileURLToPath(import.meta.url))
const root = join(here, '..', '..')
const out = join(here, 'out')
const port = Number(process.env.PORT)
if (!Number.isInteger(port) || port < 1024 || port === 7720) throw new Error('PORT: a port booked with `porter book`, never 7720')
const exe = process.argv[2] ?? join(root, 'target', 'release', 'porter')
const WIDTH = 320, HEIGHT = 330

const MB = 1024 * 1024
const running = (o) => ({ kind: 'process', canStart: false, canStop: true, stopNeedsConfirm: false, status: 'running', cpu: 0.6, rss: 52 * MB, ...o })
const stopped = ({ rss, cpu, pid, ...o }) => ({ kind: 'process', canStart: true, canStop: false, stopNeedsConfirm: false, status: 'stopped', ...o })
const svc = (project, service, title, port, extra = {}) => ({ key: `${project}/${service}`, project, projectTitle: project, service, title, port, ...extra })

// The made-up machine of the video in one of the states A-D
function snapshot(template, state) {
  const on = state === 'A' ? stopped : running
  const services = [
    on(svc('shop-app', 'web', 'web', 7600, { pid: 4101 })),
    on(svc('shop-app', 'api', 'api', 7601, { pid: 4102 })),
    on(svc('shop-app', 'db', 'db · postgres', 7602, { pid: 4103, rss: 96 * MB })),
    on(svc('blog', 'dev', 'blog dev server', 7610, { pid: 4202 })),
    on(svc('crm-bot', 'bot', 'support bot', 7620, { pid: 4303 })),
  ]
  const demo = state === 'C' || state === 'D'
  if (demo) services.push(
    running(svc('blog', 'demo', 'demo stand', 7612, { pid: 4207, activity: 'demo', rss: 41 * MB })),
    (state === 'D' ? running : stopped)(svc('blog', 'slides', 'slides', 7613, { pid: state === 'D' ? 4209 : undefined, activity: 'demo', rss: 33 * MB })),
  )
  return {
    ...template,
    registry: { ok: true, file: '/Users/dev/.porter/registry.yaml', errors: [] },
    dockerOk: true,
    crashed: 0,
    services,
    foreign: state === 'A' ? [
      { port: 3000, ports: [3000], pid: 5151, pgid: 5151, command: 'node server.js', guess: 'shop-app', canStop: true, cpu: 0.4, rss: 48 * MB },
      { port: 3001, ports: [3001], pid: 5252, pgid: 5252, command: 'node bot.js', guess: 'crm-bot', canStop: true, cpu: 0.3, rss: 39 * MB },
    ] : [],
    system: [],
    activities: demo ? [{ project: 'blog', id: 'demo', title: 'demo stand', opened: '2026-12-08', services: ['blog/demo', 'blog/slides'] }] : [],
    projects: [
      { id: 'shop-app', blocks: [7600] },
      { id: 'blog', blocks: [7610] },
      { id: 'crm-bot', blocks: [7620] },
    ],
    blockSize: 10,
  }
}

async function waitForDaemon(url) {
  for (let i = 0; i < 100; i++) {
    try { const r = await fetch(url); if (r.ok) return r.json() } catch {}
    await new Promise((r) => setTimeout(r, 200))
  }
  throw new Error(`the daemon did not answer on ${url}`)
}

const box = (b) => b && { x: b.x, y: b.y, w: b.width, h: b.height }
// The line of a service or process row that shows `text`, and the button at its end
async function rowOf(page, text) {
  const line = page.getByText(text, { exact: true }).first().locator('xpath=ancestor::*[.//button][1]')
  const row = box(await line.boundingBox()), button = box(await line.getByRole('button').last().boundingBox())
  if (!row || !button) throw new Error(`row "${text}" not found in the panel`)
  return { row, button }
}

async function shoot(browser, base, snap, state, rows) {
  const page = await browser.newPage({ viewport: { width: WIDTH, height: HEIGHT }, deviceScaleFactor: 2 })
  await page.addInitScript((first) => {
    const Real = window.EventSource
    const Fake = function (url, init) {
      if (String(url).includes('log=')) return new Real(url, init)
      const t = Object.assign(new EventTarget(), { readyState: 1, close: () => {} })
      setTimeout(() => (t.dispatchEvent(new Event('open')), t.dispatchEvent(new MessageEvent('snapshot', { data: JSON.stringify(first) }))), 0)
      return t
    }
    window.EventSource = Object.assign(Fake, { CONNECTING: 0, OPEN: 1, CLOSED: 2 })
  }, snap)
  await page.goto(base)
  await page.locator('[data-testid="group-header"]').first().waitFor()
  // expand every group: a click re-renders the list, so click the first closed header until none is left
  const closed = page.locator('[data-testid="group-header"][aria-expanded="false"]')
  for (let i = 0; i < 10 && (await closed.count()) > 0; i++) { await closed.first().click(); await page.waitForTimeout(150) }
  await page.mouse.move(0, HEIGHT - 1)
  await page.evaluate(() => document.fonts.ready)
  await page.waitForTimeout(600) // the status dots animate a change of state
  const found = {}
  for (const [name, text] of Object.entries(rows)) found[name] = await rowOf(page, text)
  await page.screenshot({ path: join(out, `panel-${state}.png`) })
  await page.close()
  return found
}

mkdirSync(out, { recursive: true })
const home = mkdtempSync(join(tmpdir(), 'porter-video-'))
const registry = join(home, 'registry.yaml')
// The browser starts first and everything after the spawn is in try: a failed launch or a missing binary must not leave a
// daemon on the booked port or the temp home behind
let browser, daemon, exited
try {
  copyFileSync(join(here, 'registry.yaml'), registry)
  browser = await chromium.launch()
  daemon = spawn(exe, ['daemon', 'run'], {
    env: { ...process.env, PORTER_PORT: String(port), PORTER_HOME: home, PORTER_REGISTRY: registry },
    stdio: ['ignore', 'ignore', 'inherit'],
  })
  exited = new Promise((resolve) => daemon.once('exit', resolve))
  const failed = new Promise((_, reject) => daemon.once('error', (e) => reject(new Error(`cannot start ${exe}: ${e.message}`))))
  const base = `http://127.0.0.1:${port}/`
  const template = await Promise.race([waitForDaemon(`${base}api/snapshot`), failed])
  const rows = {
    A: await shoot(browser, base, snapshot(template, 'A'), 'A', { stray1: '3000', stray2: '3001' }),
    B: await shoot(browser, base, snapshot(template, 'B'), 'B', {}),
    C: await shoot(browser, base, snapshot(template, 'C'), 'C', { demo: '7612', slides: '7613' }),
    D: await shoot(browser, base, snapshot(template, 'D'), 'D', { demo: '7612', slides: '7613' }),
  }
  writeFileSync(join(out, 'panel.js'), `window.PANEL = ${JSON.stringify({ width: WIDTH, height: HEIGHT, rows })}\n`)
  console.log('panel frames written to', out)
} finally {
  await browser?.close()
  // The daemon logs its stop into the home: wait for it to exit (SIGKILL after 10 s) before deleting the home
  if (daemon?.pid && daemon.exitCode === null && daemon.signalCode === null) {
    daemon.kill('SIGTERM')
    const timer = setTimeout(() => daemon.kill('SIGKILL'), 10000)
    await exited
    clearTimeout(timer)
  }
  rmSync(home, { recursive: true, force: true })
}
