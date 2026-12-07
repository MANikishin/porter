import { expect, type Page } from '@playwright/test'

// The made-up panel of the e2e specs that only look (rhythm.spec.ts, header.spec.ts): no real port, process or project,
// so their screenshots are safe for a report. `over` replaces top-level fields of the snapshot (a registry with errors,
// Docker down). The daemon's own snapshot is read once, for its shape

// A made-up panel: one project with a running service, a reservation and a crashed service with its problem line, an
// activity with one row, an outside process with a stop button, a port on the avoid list, a system listener
export function stand(template: Record<string, unknown>, over: Record<string, unknown> = {}) {
  const service = (over: Record<string, unknown>) => ({
    project: 'acme', projectTitle: 'Acme', kind: 'process', canStart: true, canStop: false, stopNeedsConfirm: false, status: 'stopped', ...over,
  })
  return {
    ...template,
    registry: { ok: true, file: '/made/up/registry.yaml', errors: [] },
    dockerOk: true,
    crashed: 1,
    services: [
      service({ key: 'acme/api', service: 'api', title: 'api server', port: 7601, status: 'running', pid: 4242, canStart: false, canStop: true, cpu: 1.1, rss: 61 * 1024 * 1024 }),
      service({ key: 'acme/hook', service: 'hook', title: 'webhook relay reserved for the staging tunnel, a long title that is cut', port: 7602, kind: 'reserved', canStart: false }),
      service({ key: 'acme/worker', service: 'worker', title: 'queue worker', port: 7603, status: 'crashed', problem: 'Error: listen EADDRINUSE :::7603', canStart: true }),
      service({ key: 'acme/preview', service: 'preview', title: 'preview stand', port: 7605, kind: 'reserved', canStart: false, activity: 'stand' }),
    ],
    foreign: [
      { port: 7650, ports: [7650], pid: 5151, pgid: 5151, command: 'python3 -m http.server', guess: 'acme', canStop: true, cpu: 0.4, rss: 12 * 1024 * 1024 },
      { port: 7651, ports: [7651], pid: 5252, command: 'node relay.js', avoid: 'a port on the avoid list', canStop: false },
    ],
    system: [{ port: 7652, ports: [7652], pid: 99, command: 'made-up-system-daemon', canStop: false }],
    activities: [{ project: 'acme', id: 'stand', title: 'demo stand', opened: '2026-12-05', services: ['acme/preview'] }],
    projects: [{ id: 'acme', blocks: [7600], cpu: 1.1, rss: 61 * 1024 * 1024 }],
    blockSize: 10,
    ...over,
  }
}

// The stand-in event stream of column.spec.ts: stays open and sends the made-up snapshot; log streams stay real
export async function openStand(page: Page, over: Record<string, unknown> = {}) {
  const real = await (await page.request.get('/api/snapshot')).json()
  await page.addInitScript((first) => {
    const Real = window.EventSource
    const w = window as unknown as { EventSource: unknown }
    const Fake = function (url: string | URL, init?: EventSourceInit) {
      if (String(url).includes('log=')) return new Real(url, init)
      const t = Object.assign(new EventTarget(), { readyState: 1, close: () => {} })
      setTimeout(() => (t.dispatchEvent(new Event('open')), t.dispatchEvent(new MessageEvent('snapshot', { data: JSON.stringify(first) }))), 0)
      return t
    }
    w.EventSource = Object.assign(Fake, { CONNECTING: 0, OPEN: 1, CLOSED: 2 })
  }, stand(real, over))
  await page.goto('/')
  for (const name of [/Acme/, /system/]) {
    const trigger = page.getByRole('button', { name })
    await expect(trigger).toBeVisible()
    if ((await trigger.getAttribute('aria-expanded')) === 'false') await trigger.click()
    await expect(trigger).toHaveAttribute('aria-expanded', 'true')
  }
}

