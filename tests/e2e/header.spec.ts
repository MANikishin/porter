import { expect, test, type Locator, type Page } from '@playwright/test'
import { openStand } from './stand.ts'

// The header's tooltips and the crashed mark (author, 2026-12-05), on the made-up panel of stand.ts: one project with
// a running service, two bookings and a crashed service; a container outside the registry is added where Docker is
// checked. Each tooltip is a title and a few lines; paths, keys and error lines are mono

test.describe.configure({ mode: 'serial', retries: 0 })

const tip = (page: Page) => page.getByTestId('header-tip')

// The lines of the open tooltip, and which of them are mono
async function lines(page: Page) {
  await expect(tip(page)).toBeVisible()
  return tip(page).getByTestId('tip-lines').first().locator(':scope > *').evaluateAll((els) => els.map((e) => ({ text: e.textContent, mono: getComputedStyle(e).fontFamily.includes('Mono') })))
}

// The pointer moves in steps: Radix keeps a tooltip open over a grace area toward its content until a later move
// leaves it, and a one-step jump sends no later move
async function hover(page: Page, l: Locator) {
  await page.mouse.move(300, 790, { steps: 8 })
  await expect(tip(page)).toHaveCount(0)
  await l.hover()
}

test('registry dot: valid, the file in mono, projects and services; the keyboard opens it too', async ({ page }) => {
  await openStand(page)
  const dot = page.getByRole('img', { name: 'Registry valid' })
  await hover(page, dot)
  expect(await lines(page)).toEqual([
    { text: 'Registry valid', mono: false },
    { text: '/made/up/registry.yaml', mono: true },
    { text: '1 project · 4 services', mono: false },
  ])
  await page.mouse.move(300, 790)
  await expect(tip(page)).toHaveCount(0)
  await dot.focus()
  await expect(tip(page)).toContainText('Registry valid')
  await page.keyboard.press('Escape')
  await expect(tip(page)).toHaveCount(0)
})

test('registry dot with errors: red, at most three error lines, then what the daemon does', async ({ page }) => {
  const issue = (line: number) => ({ level: 'error', code: 'made-up', path: [], line, message: `bad value ${line}` })
  await openStand(page, { registry: { ok: false, file: '/made/up/registry.yaml', errors: [3, 7, 9, 12].map(issue) } })
  const dot = page.getByRole('img', { name: 'Registry has errors' })
  expect(await dot.evaluate((e) => getComputedStyle(e).backgroundColor)).toBe('rgb(194, 65, 12)')
  await hover(page, dot)
  expect((await lines(page)).map((l) => l.text)).toEqual([
    'Registry has errors', '/made/up/registry.yaml', '1 project · 4 services',
    'line 3: bad value 3', 'line 7: bad value 7', 'line 9: bad value 9', '+1 more', 'the daemon keeps the last valid version',
  ])
})

test('docker dot: what it sees when reachable, what to do when not', async ({ page }) => {
  await openStand(page, { foreign: [{ port: 7660, ports: [7660], container: 'made-up-cache', command: 'redis', canStop: true }] })
  await hover(page, page.getByRole('img', { name: 'Docker reachable' }))
  expect((await lines(page)).map((l) => l.text)).toEqual(['Docker reachable', 'no container services in the registry', '1 container outside the registry'])
  await openStand(page, { dockerOk: false })
  await hover(page, page.getByRole('img', { name: 'Docker unreachable' }))
  expect((await lines(page)).map((l) => l.text)).toEqual(['Docker unreachable', 'container services are not managed', 'start Docker Desktop or the Docker engine'])
})

test('"1/4": what is counted, split by status, bookings named', async ({ page }) => {
  await openStand(page)
  const count = page.getByRole('img', { name: '1 of 4 registry services running' })
  await expect(count).toHaveText('1/4')
  await hover(page, count)
  expect((await lines(page)).map((l) => l.text)).toEqual([
    '1 of 4 registry services running', 'running: 1', 'crashed: 1', 'stopped: 2',
    'bookings without a command: 2 of the 4, running while something answers on their port',
  ])
})

test('crashed: a square "!" of lucide in the error colour with the number; named without "×"; the tooltip names them', async ({ page }) => {
  await openStand(page)
  const mark = page.getByRole('img', { name: '1 service crashed' })
  await expect(mark).toHaveText('1')
  expect(await page.locator('header').textContent()).not.toMatch(/[×✕]/)
  const icon = mark.locator('svg')
  await expect(icon).toHaveClass(/lucide-square-exclamation-point/)
  const look = await icon.evaluate((e) => ({
    colour: getComputedStyle(e).color,
    // the frame's corner in px on screen: rx in the 24-unit viewBox times the scale
    corner: parseFloat(getComputedStyle(e.querySelector('rect')!).rx) * e.getBoundingClientRect().width / 24,
    caps: [...e.querySelectorAll('line')].map((l) => getComputedStyle(l).strokeLinecap),
  }))
  expect(look).toEqual({ colour: 'rgb(194, 65, 12)', corner: 2, caps: ['square', 'square'] })
  await hover(page, mark)
  expect(await lines(page)).toEqual([{ text: '1 service crashed', mono: false }, { text: 'acme/worker', mono: true }])
})

// The platform as the page sees it: navigator.platform and, as Chromium has it, userAgentData.platform
async function asPlatform(page: Page, platform: string, uaPlatform: string) {
  await page.addInitScript(([p, ua]) => {
    Object.defineProperty(Navigator.prototype, 'platform', { get: () => p })
    Object.defineProperty(Navigator.prototype, 'userAgentData', { get: () => ({ platform: ua }) })
  }, [platform, uaPlatform])
}

for (const [name, platform, ua, label, aria, press, other] of [
  ['Windows', 'Win32', 'Windows', 'Ctrl K', 'Control+K', 'Control+k', 'Meta+k'],
  ['Linux', 'Linux x86_64', 'Linux', 'Ctrl K', 'Control+K', 'Control+k', 'Meta+k'],
  ['macOS', 'MacIntel', 'macOS', '⌘K', 'Meta+K', 'Meta+k', 'Control+k'],
] as const) {
  test(`search key on ${name}: "${label}" in the header and the legend, ${press} opens the search, ${other} does not`, async ({ page }) => {
    await asPlatform(page, platform, ua)
    await openStand(page)
    const button = page.getByRole('button', { name: `search: port, service, pid (${label})` })
    await expect(button).toHaveText(label)
    await expect(button).toHaveAttribute('aria-keyshortcuts', aria)
    await page.getByRole('button', { name: /legend/ }).click()
    const legend = page.getByRole('dialog', { name: 'Legend' })
    await expect(legend.locator('kbd').first()).toHaveText(label)
    await page.keyboard.press('Escape')
    await expect(legend).toHaveCount(0)
    const search = page.getByRole('dialog', { name: 'Search' })
    await page.locator('body').press(other)
    await page.waitForTimeout(200)
    await expect(search).toHaveCount(0)
    await page.locator('body').press(press)
    await expect(search).toBeVisible()
  })
}

// The legend explains the header with the header's own parts (Marks.tsx), so the two never differ
test('legend: a Header section with the header\'s own dots, count, crashed mark, ✎, ? and search key', async ({ page }) => {
  await openStand(page)
  const header = page.locator('header')
  await page.getByRole('button', { name: /legend/ }).click()
  const legend = page.getByRole('dialog', { name: 'Legend' })
  // The popover zooms in: measure once it has settled
  await legend.evaluate((e) => Promise.all(e.getAnimations().map((a) => a.finished)))
  const section = legend.locator('section').filter({ has: page.getByText('Header', { exact: true }) })
  await expect(section).toHaveCount(1)
  // First section: the header is what the eye meets first
  await expect(legend.locator('section').first()).toHaveText(/^Header/)
  const look = (l: Locator) => l.evaluate((e) => {
    const c = getComputedStyle(e)
    return { w: e.getBoundingClientRect().width, h: e.getBoundingClientRect().height, bg: c.backgroundColor, colour: c.color, font: c.fontFamily, size: c.fontSize }
  })
  for (const id of ['header-dot', 'header-running', 'header-crashed']) {
    const mark = section.getByTestId(id).first()
    await expect(mark).toBeVisible()
    // A dot has no text: its font is whatever it inherits; the counts carry their own font, and their height is the
    // line they stand in (25 px in the header, 19 in the legend), not their look
    const strip = ({ font, h, ...rest }: Awaited<ReturnType<typeof look>>) => (id === 'header-dot' ? { h, ...rest } : { font, ...rest })
    expect(strip(await look(mark)), id).toEqual(strip(await look(header.getByTestId(id).first())))
  }
  await expect(section.getByTestId('header-dot')).toHaveCount(2)
  for (const icon of ['lucide-square-exclamation-point', 'lucide-pencil', 'lucide-circle-help']) {
    const svg = section.locator(`svg.${icon}`)
    await expect(svg, icon).toHaveCount(1)
    // An icon is its box and its colour; the font it inherits draws nothing
    const drawn = async (l: Locator) => (({ w, h, colour }) => ({ w, h, colour }))(await look(l))
    expect(await drawn(svg), icon).toEqual(await drawn(header.locator(`svg.${icon}`)))
  }
  await expect(section.getByTestId('search-key')).toHaveText(await header.getByTestId('search-key').innerText())
  for (const text of ['registry', 'Docker', 'running', 'crashed', 'edit the registry', 'this legend', 'search']) await expect(section).toContainText(text)
  // Marks in the legend are pictures, not controls: nothing there takes focus
  expect(await section.locator('[tabindex], button').count()).toBe(0)
})

// Opening a running service in a new tab: ⌘-click on macOS, Ctrl-click on Windows and Linux (author, 2026-12-05);
// the legend names the click of the platform. window.open is replaced: nothing opens, the call is recorded
for (const [name, platform, ua, label, open, other] of [
  ['Windows', 'Win32', 'Windows', 'Ctrl-click', 'Control', 'Meta'],
  ['macOS', 'MacIntel', 'macOS', '⌘-click', 'Meta', 'Control'],
] as const) {
  test(`open in a new tab on ${name}: ${label} on a running row, not ${other}; the legend says ${label}`, async ({ page }) => {
    await asPlatform(page, platform, ua)
    await page.addInitScript(() => {
      const w = window as Window & { opened?: unknown[][] }
      w.opened = []
      window.open = (...args: unknown[]) => (w.opened!.push(args), null)
    })
    await openStand(page)
    const opened = () => page.evaluate(() => (window as Window & { opened?: unknown[][] }).opened)
    // The click is dispatched, not pressed: on a macOS host Chromium turns a real Ctrl-click into the context menu,
    // whatever platform the page is told, so a Windows Ctrl-click could not be pressed there
    const click = (key: string, mod: string) => page.locator(`[data-key="${key}"]`).getByTestId('colon')
      .dispatchEvent('click', { bubbles: true, detail: 1, metaKey: mod === 'Meta', ctrlKey: mod === 'Control' })
    await click('acme/api', other)
    expect(await opened()).toEqual([])
    await click('acme/api', open)
    expect(await opened()).toEqual([['http://localhost:7601', '_blank', 'noopener']])
    // A crashed row has nothing listening: the click selects it, opens nothing
    await click('acme/worker', open)
    expect(await opened()).toHaveLength(1)
    await page.getByRole('button', { name: /legend/ }).click()
    await expect(page.getByRole('dialog', { name: 'Legend' }).locator('kbd', { hasText: label })).toHaveCount(1)
  })
}
