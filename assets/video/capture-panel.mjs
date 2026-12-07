// Screenshots of the real panel for scene 7 of the README video.
// Usage: PORT=<a port from `porter book`> node assets/video/capture-panel.mjs [path/to/porter]
// Starts `porter daemon run` on PORT with its own PORTER_HOME and a copy of registry.yaml, replaces the panel's event
// stream with a made-up snapshot (as tests/e2e/stand.ts does), so nothing of this machine is drawn, and writes
// out/panel-a.png (with a process outside the registry on 3000), out/panel-b.png (without it) and out/panel.js
// (the stop button's and the row's boxes, which the scene reads as window.PANEL: a page opened as a file cannot fetch JSON).
// The stop button is never clicked: a click would send a real stop to the daemon.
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
const WIDTH = 320, HEIGHT = 284

const MB = 1024 * 1024
const service = (o) => ({ kind: 'process', canStart: false, canStop: true, stopNeedsConfirm: false, status: 'running', ...o })
// The made-up machine of the video
function snapshot(template, stray) {
  return {
    ...template,
    registry: { ok: true, file: '/Users/dev/.porter/registry.yaml', errors: [] },
    dockerOk: true,
    crashed: 0,
    services: [
      service({ key: 'shop-app/web', project: 'shop-app', projectTitle: 'shop-app', service: 'web', title: 'storefront', port: 7600, pid: 4101, cpu: 0.8, rss: 74 * MB }),
      service({ key: 'blog/dev', project: 'blog', projectTitle: 'blog', service: 'dev', title: 'blog dev server', port: 7610, pid: 4202, cpu: 0.5, rss: 58 * MB }),
      service({ key: 'blog/demo', project: 'blog', projectTitle: 'blog', service: 'demo', title: 'demo stand', port: 7612, pid: 4207, cpu: 0.3, rss: 41 * MB, activity: 'demo' }),
      service({ key: 'crm-bot/bot', project: 'crm-bot', projectTitle: 'crm-bot', service: 'bot', title: 'support bot', port: 7620, pid: 4303, cpu: 0.6, rss: 66 * MB }),
    ],
    foreign: stray ? [{ port: 3000, ports: [3000], pid: 5151, pgid: 5151, command: 'node server.js', guess: 'shop-app', canStop: true, cpu: 0.4, rss: 48 * MB }] : [],
    system: [],
    activities: [{ project: 'blog', id: 'demo', title: 'demo stand', opened: '2026-12-07', services: ['blog/demo'] }],
    projects: [
      { id: 'shop-app', blocks: [7600], cpu: 0.8, rss: 74 * MB },
      { id: 'blog', blocks: [7610], cpu: 0.8, rss: 99 * MB },
      { id: 'crm-bot', blocks: [7620], cpu: 0.6, rss: 66 * MB },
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

async function shoot(browser, base, snap, file) {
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
  await page.getByText('storefront').first().waitFor()
  for (const b of await page.locator('[data-testid="group-header"][aria-expanded="false"]').all()) await b.click()
  await page.mouse.move(0, HEIGHT - 1)
  await page.evaluate(() => document.fonts.ready)
  await page.waitForTimeout(600) // the status dots animate a change of state
  let stop = null, row = null
  if (snap.foreign.length) {
    const r = page.getByText('node server.js').first()
    const line = r.locator('xpath=ancestor::*[.//button][1]')
    const btn = line.getByRole('button', { name: /stop/i }).first()
    const box = await btn.boundingBox(), rb = await line.boundingBox()
    stop = box && { x: box.x, y: box.y, w: box.width, h: box.height }
    row = rb && { x: rb.x, y: rb.y, w: rb.width, h: rb.height }
  }
  await page.screenshot({ path: join(out, file) })
  await page.close()
  return { stop, row }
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
  const a = await shoot(browser, base, snapshot(template, true), 'panel-a.png')
  if (!a.stop || !a.row) throw new Error('the stray row or its stop button was not found in the panel')
  await shoot(browser, base, snapshot(template, false), 'panel-b.png')
  writeFileSync(join(out, 'panel.js'), `window.PANEL = ${JSON.stringify({ width: WIDTH, height: HEIGHT, ...a })}\n`)
  console.log('panel frames written to', out, JSON.stringify(a))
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
