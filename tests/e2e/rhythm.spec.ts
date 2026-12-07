import { expect, test, type Locator, type Page } from '@playwright/test'
import { openStand } from './stand.ts'

// Vertical rhythm of the panel (author, 2026-12-05): in the header and in every kind of row each item's optical
// centre sits on one horizontal line, with equal space above and below it. "Optical" is measured, not read from CSS:
// - text: its cap height standing on the baseline of its first line (the baseline from a zero-height probe, the cap
//   height from a canvas measure of the element's own font), so a line box's half-leading never counts;
// - glyphs that are marks, not letters (the header's ✕): their drawn ink, from the canvas;
// - an SVG: the bounding box of what it draws (`getBBox`), mapped to the page;
// - dots and buttons: their border box.
// The panel's data here is a made-up snapshot sent over a stand-in event stream: no real port, process or project.

type Kind = 'text' | 'glyph' | 'ink' | 'box'
type Ink = { top: number; bottom: number; centre: number }

// Runs in the page: the ink box (top, bottom, centre) of an element measured as `kind`
function inkBox(el: Element, kind: Kind): Ink {
  const out = (top: number, bottom: number) => ({ top, bottom, centre: (top + bottom) / 2 })
  if (kind === 'box') {
    const r = el.getBoundingClientRect()
    return out(r.top, r.bottom)
  }
  if (kind === 'ink') {
    const svg = (el.tagName.toLowerCase() === 'svg' ? el : el.querySelector('svg')) as SVGGraphicsElement
    const b = svg.getBBox()
    const m = svg.getScreenCTM()!
    const ys = [[b.x, b.y], [b.x + b.width, b.y], [b.x, b.y + b.height], [b.x + b.width, b.y + b.height]]
      .map(([x, y]) => new DOMPoint(x, y).matrixTransform(m).y)
    return out(Math.min(...ys), Math.max(...ys))
  }
  // Text: the first non-empty text node. A probe of zero height at its start sits on the first line's baseline; a
  // text node straight inside a flex or grid container is wrapped first, so the probe joins its line, not the flex
  const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT, { acceptNode: (n) => (n.textContent!.trim() ? 1 : 3) })
  const node = walker.nextNode() as Text
  if (!node) throw new Error(`no text in ${el.outerHTML.slice(0, 80)}`)
  const parent = node.parentElement!
  const wrap = /flex|grid/.test(getComputedStyle(parent).display) ? document.createElement('span') : undefined
  if (wrap) (parent.insertBefore(wrap, node), wrap.appendChild(node))
  const probe = document.createElement('span')
  probe.style.cssText = 'display:inline-block;width:0;height:0;vertical-align:baseline'
  node.parentElement!.insertBefore(probe, node)
  const baseline = probe.getBoundingClientRect().top
  const cs = getComputedStyle(node.parentElement!)
  probe.remove()
  if (wrap) (parent.insertBefore(node, wrap), wrap.remove())
  const ctx = document.createElement('canvas').getContext('2d')!
  ctx.font = `${cs.fontStyle} ${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`
  if (kind === 'glyph') {
    const m = ctx.measureText(node.textContent!.trim())
    return out(baseline - m.actualBoundingBoxAscent, baseline + m.actualBoundingBoxDescent)
  }
  return out(baseline - ctx.measureText('H').actualBoundingBoxAscent, baseline)
}

// How far the space above an item may differ from the space below it. 0.5 px everywhere, macOS being the strict
// reference, except for the ink of texts and glyphs on Windows (author, 2026-12-07, POR-42). The panel ships no fonts,
// so Windows draws the rows in its fallbacks (Consolas, Segoe UI) through DirectWrite; there the service rows measured
// (Chromium at ratio 1, run 47887971086): the ":" 0.63 px (6.19 above, 6.81 below), CPU/RAM 0.66, the description 0.32,
// while every box stood exact. 0.75 is the largest measured plus a small margin, not a pixel. Boxes (dots, buttons, the
// SVG marks) and the spread of centres stay at 0.5 on every OS
const INK_LIMIT = process.platform === 'win32' ? 0.75 : 0.5
const BOX_LIMIT = 0.5
const limitFor = (kind: Kind) => (kind === 'text' || kind === 'glyph' ? INK_LIMIT : BOX_LIMIT)

// Measures every item and checks the rule against a band [top, bottom]: all centres within 0.5 px of each other, and
// for each item the space above (item top − band top) equal to the space below (band bottom − item bottom) within its
// kind's limit (`limitFor`). Each item is a soft check, so one red run names every item over its limit
async function expectOnOneLine(name: string, band: { top: number; bottom: number }, items: Record<string, [Locator, Kind]>) {
  const measured: Record<string, Ink> = {}
  // inkBox is self-contained: Playwright sends its source to the page
  for (const [key, [l, kind]] of Object.entries(items)) measured[key] = await l.evaluate(inkBox, kind)
  const report = Object.entries(measured).map(([k, m]) =>
    `${k}: centre ${(m.centre - band.top).toFixed(2)}, above ${(m.top - band.top).toFixed(2)}, below ${(band.bottom - m.bottom).toFixed(2)}`,
  ).join('\n')
  const centres = Object.values(measured).map((m) => m.centre)
  expect(Math.max(...centres) - Math.min(...centres), `${name}: centres apart\n${report}`).toBeLessThanOrEqual(BOX_LIMIT)
  for (const [k, m] of Object.entries(measured)) {
    expect.soft(Math.abs((m.top - band.top) - (band.bottom - m.bottom)), `${name}, ${k}: space above vs below\n${report}`)
      .toBeLessThanOrEqual(limitFor(items[k][1]))
  }
  return measured
}
// The band of a row's first line: below its top hairline, 19 px; a row of one line ends there
async function firstLine(row: Locator) {
  return row.evaluate((e) => {
    const r = e.getBoundingClientRect()
    const top = r.top + parseFloat(getComputedStyle(e).borderTopWidth)
    return { top, bottom: top + 19, rowBottom: r.bottom }
  })
}

test.describe.configure({ mode: 'serial', retries: 0 })

// The items of a row on its first line: dot, port, ":", description, and the CPU/RAM cells and ▶/■ when they show
async function rowItems(row: Locator) {
  const items: Record<string, [Locator, Kind]> = {
    dot: [row.getByTestId('dot'), 'box'],
    port: [row.locator(':scope > :nth-child(3)'), 'text'],
    // A colon is a mark, not a letter: its ink sits between the baseline and the x-height, never at the cap height
    colon: [row.getByTestId('colon'), 'glyph'],
    description: [row.getByTestId('desc'), 'text'],
  }
  for (const id of ['cpu', 'ram']) if ((await row.getByTestId(id).textContent())?.trim()) items[id] = [row.getByTestId(id), 'text']
  const button = row.getByRole('button', { name: /^(start|stop) / })
  if (await button.count()) (items.button = [button, 'box'], items.mark = [button.locator('svg'), 'ink'])
  return items
}

// A control's box against its band, by layout: the space above and below, and whether its edges fall on whole CSS
// pixels. A half pixel of layout is drawn where the engine rounds it (Chromium put an 18 px button in a 19 px band
// 1 px above and 0 below, at device pixel ratios 1 and 2 alike), so equal halves by layout are not equal on screen
async function boxIn(l: Locator, band: { top: number; bottom: number }) {
  const r = await l.evaluate((e) => { const b = e.getBoundingClientRect(); return { top: b.top, bottom: b.bottom } })
  const above = r.top - band.top
  const below = band.bottom - r.bottom
  return { above, below, whole: [above, below, r.bottom - r.top].every((v) => Math.abs(v - Math.round(v)) < 0.01) }
}

// The pixels of a one-CSS-pixel-wide column of the page, top to bottom, at the page's device pixel ratio: what is drawn
async function column(page: Page, x: number, top: number, height: number) {
  const png = (await page.screenshot({ clip: { x, y: top, width: 1, height } })).toString('base64')
  return page.evaluate(async (png) => {
    const img = new Image()
    img.src = `data:image/png;base64,${png}`
    await img.decode()
    const canvas = document.createElement('canvas')
    canvas.width = img.naturalWidth
    canvas.height = img.naturalHeight
    const ctx = canvas.getContext('2d')!
    ctx.drawImage(img, 0, 0)
    const d = ctx.getImageData(0, 0, 1, img.naturalHeight).data
    return Array.from({ length: img.naturalHeight }, (_, y) => `${d[y * 4]},${d[y * 4 + 1]},${d[y * 4 + 2]}`)
  }, png)
}

// Runs of a column: [is background, length in device pixels], the background being its most common colour
function runs(col: string[]) {
  const count = new Map<string, number>()
  for (const c of col) count.set(c, (count.get(c) ?? 0) + 1)
  const bg = [...count].sort((a, b) => b[1] - a[1])[0][0]
  const out: [boolean, number][] = []
  for (const c of col) {
    const last = out.at(-1)
    if (last && last[0] === (c === bg)) last[1]++
    else out.push([c === bg, 1])
  }
  return out
}

test('header: wordmark, dots, counts, ✎, ? and the search key on the middle of the header', async ({ page }) => {
  await openStand(page)
  const h = page.locator('header')
  // The band is the header's 25 px above its 1 px line; the header stays 26 px
  const band = await h.evaluate((e) => { const r = e.getBoundingClientRect(); return { top: r.top, bottom: r.bottom - 1, height: r.height } })
  expect(band.height).toBe(26)
  const search = h.getByRole('button', { name: /search/ })
  await expectOnOneLine('header', band, {
    wordmark: [h.getByRole('img', { name: 'Porter' }), 'ink'],
    registry: [h.getByTestId('header-dot').first(), 'box'],
    docker: [h.getByTestId('header-dot').last(), 'box'],
    running: [h.getByTestId('header-running'), 'text'],
    crashed: [h.getByTestId('header-crashed'), 'text'],
    crashedIcon: [h.getByTestId('header-crashed').locator('svg'), 'ink'],
    edit: [h.getByRole('button', { name: /edit/ }), 'box'],
    editIcon: [h.getByRole('button', { name: /edit/ }).locator('svg'), 'ink'],
    legend: [h.getByRole('button', { name: /legend/ }), 'box'],
    legendIcon: [h.getByRole('button', { name: /legend/ }).locator('svg'), 'ink'],
    search: [search, 'box'],
    searchKey: [search, 'text'],
  })
})

test('service rows: dot, port, ":", name, CPU/RAM and ▶/■ on one line; the problem line centred under it', async ({ page }) => {
  await openStand(page)
  for (const key of ['acme/api', 'acme/hook', 'acme/worker']) {
    const row = page.locator(`[data-key="${key}"]`)
    const line = await firstLine(row)
    await expectOnOneLine(key, line, await rowItems(row))
    // Heights unchanged: 20 px, 40 with a problem line
    expect(line.rowBottom - line.top + 1).toBe(key === 'acme/worker' ? 40 : 20)
  }
  const worker = page.locator('[data-key="acme/worker"]')
  const line = await firstLine(worker)
  await expectOnOneLine('problem line', { top: line.bottom, bottom: line.rowBottom }, { problem: [worker.getByTestId('problem'), 'text'] })
})

test('activity header: icon, title and date on one line, the icon on the rows\' dots', async ({ page }) => {
  await openStand(page)
  const header = page.getByTestId('activity-header')
  const line = await firstLine(header)
  expect(line.rowBottom).toBe(line.bottom)
  const { icon } = await expectOnOneLine('activity header', line, {
    icon: [header.locator('svg'), 'ink'],
    title: [header.getByTestId('activity-title'), 'text'],
    date: [header.getByTestId('activity-opened'), 'text'],
  })
  const row = page.locator('[data-key="acme/preview"]')
  const dot = await row.getByTestId('dot').evaluate(inkBox, 'box' as Kind)
  expect(Math.abs((icon.centre - line.top) - (dot.centre - (await firstLine(row)).top))).toBeLessThanOrEqual(0.5)
})

test('group headers: chevron, caps title, block port, count and CPU/RAM on one line', async ({ page }) => {
  await openStand(page)
  const headers = await page.getByTestId('group-header').all()
  expect(headers.length).toBe(3)
  for (const g of headers) {
    const items: Record<string, [Locator, Kind]> = { title: [g.getByTestId('caps'), 'text'], count: [g.getByTestId('group-count'), 'text'] }
    if (await g.locator('svg').count()) items.chevron = [g.locator('svg'), 'ink']
    for (const id of ['group-port', 'cpu', 'ram']) if ((await g.getByTestId(id).textContent())?.trim()) items[id] = [g.getByTestId(id), 'text']
    const line = await firstLine(g)
    expect(line.rowBottom).toBe(line.bottom)
    await expectOnOneLine(`group ${await g.getByTestId('caps').textContent()}`, line, items)
  }
})

test('rows outside the registry and system rows: the same line; the avoid list\'s problem line centred', async ({ page }) => {
  await openStand(page)
  for (const port of [7650, 7651, 7652]) {
    const row = page.locator(`[data-port="${port}"]`)
    const line = await firstLine(row)
    await expectOnOneLine(`outside ${port}`, line, await rowItems(row))
    expect(line.rowBottom - line.top + 1).toBe(port === 7651 ? 40 : 20)
    if (port === 7651) await expectOnOneLine('avoid problem line', { top: line.bottom, bottom: line.rowBottom }, { problem: [row.getByTestId('problem'), 'text'] })
  }
})

test('an expanded description grows down by whole lines; its first line stays the reference of the dot and ▶/■', async ({ page }) => {
  await openStand(page)
  const row = page.locator('[data-key="acme/hook"]')
  const desc = row.getByTestId('desc')
  await desc.click({ position: { x: 10, y: 9 } })
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
  const line = await firstLine(row)
  const height = line.rowBottom - line.top + 1
  expect(height).toBeGreaterThan(20)
  // Whole 19 px lines, within the layout's 1/64 px rounding of a fractional cap height
  expect(Math.abs((height - 1) / 19 - Math.round((height - 1) / 19))).toBeLessThan(0.1 / 19)
  await expectOnOneLine('expanded row', line, await rowItems(row))
})

test('▶/■ of a row: 1 px above and below between the hairlines, on whole pixels, as drawn; its mark on whole pixels', async ({ page }) => {
  await openStand(page)
  for (const sel of ['[data-key="acme/api"]', '[data-key="acme/worker"]', '[data-port="7650"]']) {
    const row = page.locator(sel)
    const line = await firstLine(row)
    const button = row.getByRole('button', { name: /^(start|stop) / })
    // By layout: 17 px, 1 px under the row's hairline and 1 px over the next row's (the band is 19 px)
    expect(await boxIn(button, line), sel).toEqual({ above: 1, below: 1, whole: true })
    // The mark (▶ or ■): its box on whole CSS pixels, centred in the button
    const mark = await button.locator('svg').evaluate((e, btn) => {
      const m = e.getBoundingClientRect()
      return { top: m.top - btn.top, left: m.left - btn.left, bottom: btn.bottom - m.bottom, right: btn.right - m.right }
    }, await button.evaluate((e) => { const r = e.getBoundingClientRect(); return { top: r.top, left: r.left, bottom: r.bottom, right: r.right } }))
    for (const v of Object.values(mark)) expect(Math.abs(v - Math.round(v)), `${sel} mark ${JSON.stringify(mark)}`).toBeLessThan(0.01)
    expect(mark.top, `${sel} mark ${JSON.stringify(mark)}`).toBe(mark.bottom)
    expect(mark.left, `${sel} mark ${JSON.stringify(mark)}`).toBe(mark.right)
    // As drawn: a column through the button, inside its border and clear of its mark, from the row's hairline to the
    // next row's: hairline, gap, border, inside, border, gap, hairline; the two gaps equal, at least one device pixel.
    // The crashed row has its problem line below, not a hairline: its first line is held by layout above
    if (sel.includes('worker')) continue
    const b = await button.evaluate((e) => e.getBoundingClientRect().left)
    const r = runs(await column(page, Math.round(b) + 3, line.top - 1, 21))
    expect(r.map(([bg]) => bg), `${sel}: ${JSON.stringify(r)}`).toEqual([false, true, false, true, false, true, false])
    expect(r[1][1], `${sel}: ${JSON.stringify(r)}`).toBe(r[5][1])
  }
})

test('header buttons ✎, ? and the search key: 21 px, 2 px above and below in the header\'s 25 px, on whole pixels', async ({ page }) => {
  await openStand(page)
  const h = page.locator('header')
  const band = await h.evaluate((e) => { const r = e.getBoundingClientRect(); return { top: r.top, bottom: r.bottom - 1 } })
  for (const name of [/edit/, /legend/, /search/]) {
    const button = h.getByRole('button', { name })
    expect(await boxIn(button, band), String(name)).toEqual({ above: 2, below: 2, whole: true })
    // ✎ and ?: the icon's box on whole pixels too, as many above as below
    if (await button.locator('svg').count()) {
      const b = await button.evaluate((e) => { const r = e.getBoundingClientRect(); return { top: r.top, bottom: r.bottom } })
      expect(await boxIn(button.locator('svg'), b), `${name} icon`).toMatchObject({ whole: true })
      const i = await boxIn(button.locator('svg'), b)
      expect(i.above, `${name} icon`).toBe(i.below)
    }
  }
})
