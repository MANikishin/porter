import { spawn } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test, type Page } from '@playwright/test'

// WCAG contrast of two computed colours ("rgb(r, g, b)")
function contrast(a: string, b: string) {
  const lum = (c: string) => {
    const [r, g, bl] = c.match(/\d+/g)!.slice(0, 3).map((v) => {
      const x = Number(v) / 255
      return x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4
    })
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl
  }
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x)
  return (hi + 0.05) / (lo + 0.05)
}

// Background and text colour of a button at rest and under the pointer; the hover waits for the transition
async function buttonColours(page: Page, button: ReturnType<Page['locator']>) {
  const read = () => button.evaluate((e) => [getComputedStyle(e).backgroundColor, getComputedStyle(e).color])
  await page.mouse.move(0, 0)
  await expect.poll(async () => (await read())[0]).toBe((await read())[0])
  const rest = await read()
  await button.hover()
  await expect.poll(async () => (await read())[0]).not.toBe(rest[0])
  await page.waitForTimeout(300)
  return { rest, hover: await read() }
}

// Один демон на все тесты, состояние служб переходит из теста в тест — только последовательно и без повторов
test.describe.configure({ mode: 'serial', retries: 0 })

// Запущенная тестом служба переживает демон: гасим её и при упавшем тесте (только demo/web — свою фикстуру)
test.afterAll(async ({ request }) => {
  await request.post('/api/stop?key=demo%2Fweb', { headers: { 'X-Porter': '1' } })
})

// Неактивные проекты свёрнуты по умолчанию; «Демо» становится активным после падения demo/broken,
// поэтому раскрываем только если свёрнут — щелчок по открытой группе её бы закрыл.
// Порядок тестов важен лишь здесь; остальное от него не зависит.
async function expand(page: Page, name: RegExp) {
  const trigger = page.getByRole('button', { name })
  await expect(trigger).toBeVisible()
  if ((await trigger.getAttribute('aria-expanded')) === 'false') await trigger.click()
  await expect(trigger).toHaveAttribute('aria-expanded', 'true')
}

test('кнопки ▶/■ всех строк — на одной вертикали', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  await expand(page, /system/)
  const toggles = page.getByTestId('toggle')
  await expect(toggles.first()).toBeVisible()
  const xs = await toggles.evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().right)))
  expect(new Set(xs).size).toBe(1)
  // Строка ровно 20 px: волосяная линия входит в высоту
  expect((await page.locator('[data-key="demo/web"]').boundingBox())?.height).toBe(20)
})

test('значки статуса всех строк — на одной вертикали', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  await expand(page, /system/)
  const dots = page.getByTestId('dot')
  await expect(dots.first()).toBeVisible()
  expect(await dots.count()).toBeGreaterThanOrEqual(3)
  const xs = await dots.evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().left)))
  expect(new Set(xs).size).toBe(1)
})

// T15 step 0: palette Wada Sanzo #335 (author, 2026-12-04). Brand, 2026-12-04: the mug and the word "porter" gave way
// to the PORTER wordmark alone, so the header no longer has a mark of its own nor the visible word: the wordmark is one
// image named "Porter", 16 px tall (cap height 12 px), letters in ink and bridges in #82241f
test('palette #335 canvas; the header shows the PORTER wordmark in ink with red bridges', async ({ page }) => {
  await page.goto('/')
  expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe('rgb(254, 245, 232)')
  const header = page.locator('header')
  const wordmark = header.getByRole('img', { name: 'Porter', exact: true })
  await expect(wordmark).toBeVisible()
  const box = (await wordmark.boundingBox())!
  expect(box.height).toBe(16)
  // The viewBox is 328.6 x 64, so 16 px tall is 82.15 px wide
  expect(Math.round(box.width)).toBe(82)
  // Ink: the letters take currentColor, which is the foreground token
  const letters = wordmark.locator('svg path:not(.porter-accent)')
  expect(await letters.evaluate((e) => getComputedStyle(e).fill)).toBe('rgb(26, 34, 38)')
  expect(await wordmark.locator('svg .porter-accent').evaluate((e) => getComputedStyle(e).fill)).toBe('rgb(130, 36, 31)')
  // No mug and no visible word: the wordmark is the name
  await expect(header.getByTestId('mark')).toHaveCount(0)
  await expect(header.getByText('porter', { exact: true })).toHaveCount(0)
})

// Brand: the favicon and the manifest icon are assets/brand/porter-favicon.svg itself (served by the build). It has
// fixed colours, not currentColor (black outside a page), and follows the system theme (author, 2026-12-05): ink
// letters, light letters in a dark theme, bridges #82241f in both. A browser tab gives no DOM to measure, so the
// icon is opened as a document of its own, where the same media query applies
test('favicon and manifest icon are the P[:] favicon of assets/brand, light letters in a dark theme', async ({ page, request }) => {
  await page.goto('/')
  const source = readFileSync(fileURLToPath(new URL('../../assets/brand/porter-favicon.svg', import.meta.url)), 'utf8')
  const href = await page.locator('link[rel="icon"]').getAttribute('href')
  expect(await (await request.get(href!)).text()).toBe(source)
  const manifest = await (await request.get('/manifest.webmanifest')).json()
  expect(manifest.icons).toEqual([{ src: href, sizes: 'any', type: 'image/svg+xml' }])
  const fills = async (scheme: 'light' | 'dark') => {
    await page.emulateMedia({ colorScheme: scheme })
    await page.goto(href!)
    return page.evaluate(() => [...document.querySelectorAll('path')].map((e) => getComputedStyle(e).fill))
  }
  expect(await fills('light')).toEqual(['rgb(130, 36, 31)', 'rgb(26, 34, 38)'])
  expect(await fills('dark')).toEqual(['rgb(130, 36, 31)', 'rgb(254, 245, 232)'])
})

// T15 step 2: the strip covers the fixture's one block (blocks: [7720], block_size 10), not v0.1's 7600–7729
test('port strip: one cell per port of the user\'s blocks', async ({ page }) => {
  await page.goto('/')
  const strip = page.getByTestId('port-strip')
  await expect(strip).toHaveAttribute('aria-label', 'port map 7720–7729')
  const ports = await strip.locator('[data-strip-port]').evaluateAll((els) => els.map((e) => Number(e.getAttribute('data-strip-port'))))
  expect(ports).toEqual([7720, 7721, 7722, 7723, 7724, 7725, 7726, 7727, 7728, 7729])
  await expect(strip.getByTestId('strip-gap')).toHaveCount(0)
})

// T15 step 3: CPU and RAM per service and per project, in fixed-width cells: measured, the same x in every row and
// every group header, whatever the values (the user rule on aligned indicators)
test('CPU and RAM cells stand in one column in every row and header', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  await expand(page, /system/)
  const web = page.locator('[data-key="demo/web"]')
  await web.getByTestId('toggle').click()
  await expect(web.getByTestId('dot')).toHaveAttribute('aria-label', RUNNING_BY_PORTER, { timeout: 20000 })
  try {
    // A running service has numbers, a stopped one an empty cell of the same width
    await expect(web.getByTestId('cpu')).toHaveText(/^\d+(\.\d)?%$/, { timeout: 20000 })
    await expect(web.getByTestId('ram')).toHaveText(/^(<1M|\d+M|\d+(\.\d)?G)$/)
    await expect(page.locator('[data-key="demo/tunnel"]').getByTestId('cpu')).toHaveText('')
    // The project header sums its services
    await expect(page.getByRole('button', { name: /Демо/ }).getByTestId('ram')).toHaveText(/\S/)
    for (const id of ['cpu', 'ram']) {
      const cells = page.getByTestId(id)
      expect(await cells.count()).toBeGreaterThanOrEqual(6)
      const edges = await cells.evaluateAll((els) => els.map((e) => {
        const r = e.getBoundingClientRect()
        return `${Math.round(r.left)}-${Math.round(r.right)}`
      }))
      expect(new Set(edges).size, `${id}: ${edges.join(' ')}`).toBe(1)
    }
    // The button column did not move: ▶/■ still at one x, rows still 20 px
    const toggles = await page.getByTestId('toggle').evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().right)))
    expect(new Set(toggles).size).toBe(1)
    expect((await web.boundingBox())?.height).toBe(20)
  } finally {
    await web.getByTestId('toggle').click()
    await expect(web.getByTestId('toggle')).toHaveAttribute('aria-label', 'start demo/web', { timeout: 20000 })
  }
})

// T15 step 4: an open activity is a sub-group of its project, with its title and the day it was opened.
// The fixture has none: the test opens an empty one through the panel's edit API and releases it at the end
test('an open activity is a sub-group of its project with its title and opened date', async ({ page, request }) => {
  const edit = (op: string, q: string) => request.post(`/api/edit/${op}?${q}`, { headers: { 'X-Porter': '1' } })
  const d = new Date()
  const today = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
  expect(await (await edit('activity', 'project=demo&id=e2e-stand&title=e2e%20stand')).json()).toEqual({ ok: true })
  try {
    await page.goto('/')
    await expand(page, /Демо/)
    const group = page.getByRole('group', { name: 'activity e2e stand' })
    await expect(group).toBeVisible()
    await expect(group.getByTestId('activity-header')).toContainText('e2e stand')
    const opened = group.getByTestId('activity-opened')
    await expect(opened).toHaveText(today)
    // After the project's own rows; the date ends where the rows' CPU/RAM cells end
    const lastRow = (await page.locator('[data-key="demo/broken"]').boundingBox())!
    expect((await group.boundingBox())!.y).toBeGreaterThanOrEqual(lastRow.y + lastRow.height)
    const ramRight = await page.locator('[data-key="demo/web"]').getByTestId('ram').evaluate((e) => Math.round(e.getBoundingClientRect().right))
    expect(await opened.evaluate((e) => Math.round(e.getBoundingClientRect().right))).toBe(ramRight)
    // An empty activity has nothing active: "only active" hides it
    await onlyActive(page).click()
    await expect(group).toHaveCount(0)
    await onlyActive(page).click()
    await expect(group).toBeVisible()
  } finally {
    expect(await (await edit('release', 'project=demo&activity=e2e-stand')).json()).toEqual({ ok: true })
  }
  await expect(page.getByRole('group', { name: 'activity e2e stand' })).toHaveCount(0)
})

test('строка проблемы — только у упавшей службы', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  await expect(page.getByTestId('problem')).toHaveCount(0)
  await page.locator('[data-key="demo/broken"]').getByTestId('toggle').click()
  await expect(page.locator('[data-key="demo/broken"]').getByTestId('problem')).toContainText('EADDRINUSE')
  await expect(page.getByTestId('problem')).toHaveCount(1)
})

test('скрытое окно закрывает поток лога, возврат — открывает', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  await page.locator('[data-key="demo/web"]').click()
  const log = page.getByTestId('log')
  // Открытие лога не пересоздаёт список: раскрытая группа остаётся раскрытой
  await expect(page.locator('[data-key="demo/web"]')).toBeVisible()
  await expect(log).toHaveAttribute('data-stream', 'open')
  const setVisibility = (state: 'hidden' | 'visible') =>
    page.evaluate((s) => {
      Object.defineProperty(document, 'visibilityState', { value: s, configurable: true })
      document.dispatchEvent(new Event('visibilitychange'))
    }, state)
  await setVisibility('hidden')
  await expect(log).toHaveAttribute('data-stream', 'closed')
  await setVisibility('visible')
  await expect(log).toHaveAttribute('data-stream', 'open')
})

test('клавиатура: ↓ выбирает, Enter открывает лог, / — фильтр', async ({ page }) => {
  await page.goto('/')
  // Ждём снимок: до него списка нет и ↓ нечего выбирать. Ряды свёрнутой группы не в DOM — ждём заголовок.
  await expect(page.getByRole('button', { name: /Демо/ })).toBeVisible()
  await page.locator('body').press('ArrowDown')
  await expect(page.locator('[data-selected="true"]')).toHaveCount(1)
  await page.locator('body').press('Enter')
  await expect(page.getByTestId('log')).toBeVisible()
  await page.locator('body').press('/')
  await expect(page.getByPlaceholder('filter')).toBeFocused()
})

test('бронь только выбирается: лога у неё нет', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const tunnel = page.locator('[data-key="demo/tunnel"]')
  await tunnel.click()
  await expect(tunnel).toHaveAttribute('data-selected', 'true')
  await expect(tunnel).toHaveAttribute('aria-current', 'true')
  await page.locator('body').press('Enter')
  await expect(page.getByTestId('log')).toHaveCount(0)
})

test('демон не предлагает остановить сам себя', async ({ request }) => {
  const snap = await (await request.get('/api/snapshot')).json()
  expect(snap.foreign.map((f: { port: number }) => f.port)).not.toContain(7725)
  expect(snap.system).toContainEqual(expect.objectContaining({ port: 7725, canStop: false }))
})

test('клавиши по коду клавиши: русская раскладка; лог не прыгает вниз, пока его читают', async ({ page }) => {
  // В русской раскладке клавиша «/» даёт «.», а «S» — «ы»: сопоставление по e.code
  const press = (key: string, code: string) =>
    page.evaluate(([k, c]) => document.body.dispatchEvent(new KeyboardEvent('keydown', { key: k, code: c, bubbles: true, cancelable: true })), [key, code])
  await page.goto('/')
  await expand(page, /Демо/)
  const web = page.locator('[data-key="demo/web"]')
  await web.click()
  await expect(web).toHaveAttribute('data-selected', 'true')
  await page.getByRole('button', { name: 'close log' }).click()
  await expect(page.getByTestId('log')).toHaveCount(0)
  await press('.', 'Slash')
  await expect(page.getByPlaceholder('filter')).toBeFocused()

  // S — только на demo/web: запускаем, чтобы в логе пошли строки, и в конце останавливаем
  await web.click()
  await press('ы', 'KeyS')
  await expect(web.getByTestId('toggle')).toHaveAttribute('aria-label', 'stop demo/web', { timeout: 20000 })
  const box = page.getByTestId('log-lines')
  await expect.poll(() => box.evaluate((el) => el.scrollHeight > el.clientHeight * 2), { timeout: 20000 }).toBe(true)
  await expect.poll(() => box.evaluate((el) => el.scrollTop + el.clientHeight >= el.scrollHeight - 2)).toBe(true)
  // The panel learns the reader left the tail from the scroll event, which fires a frame later: wait for it, or lines
  // arriving in that frame still follow the tail (a real race, seen 6 in 10 once style B changed the list's timing)
  await box.evaluate((el) => new Promise((done) => {
    el.addEventListener('scroll', () => done(null), { once: true })
    el.scrollTop = 0
  }))
  const total = () => box.evaluate((el) => el.scrollHeight)
  const before = await total()
  await expect.poll(total).toBeGreaterThan(before)
  expect(await box.evaluate((el) => el.scrollTop)).toBe(0)
  // Вернулся вниз — снова следует за хвостом
  await box.evaluate((el) => (el.scrollTop = el.scrollHeight))
  const after = await total()
  await expect.poll(total).toBeGreaterThan(after)
  await expect.poll(() => box.evaluate((el) => el.scrollTop + el.clientHeight >= el.scrollHeight - 2)).toBe(true)

  await web.click()
  await press('ы', 'KeyS')
  await expect(web.getByTestId('toggle')).toHaveAttribute('aria-label', 'start demo/web', { timeout: 20000 })
})

test('поток снимков оборвался — «демон недоступен» в шапке, кнопки выключены до возврата потока', async ({ page, request }) => {
  const snap = await (await request.get('/api/snapshot')).text()
  // Только поток снимков (без ?log=): первое подключение отдаёт один снимок и закрывается,
  // переподключения отклоняются — как упавший демон. Настоящий демон не трогаем.
  const events = (u: URL) => u.pathname === '/api/events' && !u.searchParams.has('log')
  let calls = 0
  await page.route(events, (route) =>
    ++calls === 1
      ? route.fulfill({ status: 200, headers: { 'content-type': 'text/event-stream' }, body: `event: snapshot\ndata: ${snap}\n\n` })
      : route.abort('connectionrefused'),
  )
  await page.goto('/')
  await expand(page, /Демо/)
  const marker = page.getByRole('status').filter({ hasText: 'daemon unavailable' })
  const toggle = page.locator('[data-key="demo/web"]').getByTestId('toggle')
  await expect(marker).toBeVisible()
  await expect(toggle).toBeDisabled()
  await page.unroute(events)
  await expect(marker).toHaveCount(0, { timeout: 15000 })
  await expect(toggle).toBeEnabled()
})

// T15 review: a snapshot of v0.1's shape (its Node daemon was removed in T19) has no v2 fields;
// the panel draws it with no activities and no port strip instead of a blank page
test('a snapshot without the v2 fields (v0.1 daemon) still draws the panel', async ({ page, request }) => {
  const { activities: _a, projects: _p, blockSize: _b, ...v01 } = await (await request.get('/api/snapshot')).json()
  const events = (u: URL) => u.pathname === '/api/events' && !u.searchParams.has('log')
  await page.route(events, (route) => route.fulfill({ status: 200, headers: { 'content-type': 'text/event-stream' }, body: `event: snapshot\ndata: ${JSON.stringify(v01)}\n\n` }))
  const errors: string[] = []
  page.on('pageerror', (e) => errors.push(e.message))
  await page.goto('/')
  await expand(page, /Демо/)
  await expect(page.locator('[data-key="demo/web"]')).toBeVisible()
  await expect(page.getByTestId('port-strip')).toHaveCount(0)
  await page.getByRole('button', { name: 'edit registry (E)' }).click()
  await expect(page.getByRole('dialog', { name: 'Edit registry' })).toBeVisible()
  expect(errors).toEqual([])
  await page.unroute(events)
})

test('⌘-клик по работающей службе открывает её в новой вкладке, по остановленной — нет', async ({ page }) => {
  // ⌘-click on macOS, Ctrl-click on Windows and Linux: ControlOrMeta picks by the host, as the panel does (lib/platform.ts)
  // Подмена window.open: ничего не открываем, только запоминаем адрес
  await page.addInitScript(() => {
    const w = window as Window & { opened?: unknown[][] }
    w.opened = []
    window.open = (...args: unknown[]) => (w.opened!.push(args), null)
  })
  const opened = () => page.evaluate(() => (window as Window & { opened?: unknown[][] }).opened)
  await page.goto('/')
  await expand(page, /Демо/)
  const web = page.locator('[data-key="demo/web"]')
  await expect(web.getByTestId('toggle')).toHaveAttribute('aria-label', 'start demo/web')
  await web.click({ modifiers: ['ControlOrMeta'] })
  expect(await opened()).toEqual([])

  // Только demo/web — своя фикстура: запускаем и в конце останавливаем (своя служба — без диалога)
  await web.getByTestId('toggle').click()
  await expect(web.getByTestId('dot')).toHaveAttribute('aria-label', RUNNING_BY_PORTER, { timeout: 20000 })
  await web.click({ modifiers: ['ControlOrMeta'] })
  expect(await opened()).toEqual([['http://localhost:7722', '_blank', 'noopener']])
  await web.getByTestId('toggle').click()
  await expect(web.getByTestId('toggle')).toHaveAttribute('aria-label', 'start demo/web', { timeout: 20000 })
})

// Счётчик заголовка группы: «запущено/всего» — всегда из всех служб группы, и при фильтре тоже
// T15 step 5: a running process service's label says who started it; demo/web is always started by the tests
const RUNNING_BY_PORTER = 'running · started by porter'
const groupCount = (page: Page, name: RegExp) => page.getByRole('button', { name }).getByTestId('group-count')
const onlyActive = (page: Page) => page.getByRole('switch', { name: 'only active' })
const pressCode = (page: Page, key: string, code: string, altKey = false) =>
  page.evaluate((init) => document.body.dispatchEvent(new KeyboardEvent('keydown', { ...init, bubbles: true, cancelable: true })), { key, code, altKey })

test('счётчик группы: 0/3 → 1/3 после старта demo/web', async ({ page }) => {
  await page.goto('/')
  const count = groupCount(page, /Демо/)
  await expect(count).toHaveText('0/3')
  await expand(page, /Демо/)
  // Только demo/web — своя фикстура: запускаем и в конце останавливаем (своя служба — без диалога)
  const web = page.locator('[data-key="demo/web"]')
  await expect(web.getByTestId('toggle')).toHaveAttribute('aria-label', 'start demo/web')
  await web.getByTestId('toggle').click()
  await expect(web.getByTestId('dot')).toHaveAttribute('aria-label', RUNNING_BY_PORTER, { timeout: 20000 })
  await expect(count).toHaveText('1/3')
  await web.getByTestId('toggle').click()
  await expect(web.getByTestId('toggle')).toHaveAttribute('aria-label', 'start demo/web', { timeout: 20000 })
  await expect(count).toHaveText('0/3')
})

test('счётчики всех заголовков групп — в одной колонке, виден и у свёрнутой группы', async ({ page }) => {
  await page.goto('/')
  const system = page.getByRole('button', { name: /system/ })
  await expect(system).toHaveAttribute('aria-expanded', 'false')
  await expect(system.getByTestId('group-count')).toBeVisible()
  // Заголовки: «Демо», «вне реестра», «системное»
  const counts = page.getByTestId('group-count')
  await expect(counts).toHaveCount(3)
  const edges = await counts.evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().right)))
  expect(new Set(edges).size).toBe(1)
  const ports = page.getByTestId('group-port')
  await expect(ports).toHaveCount(3)
  expect(new Set(await ports.evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().right)))).size).toBe(1)
  // Ширина ячейки — по самому широкому варианту «100/100» («системное» бывает больше 99), а не по своему тексту:
  // иначе колонка гуляет от цифр
  const fits = await counts.evaluateAll((els) =>
    els.map((e) => {
      const probe = e.cloneNode() as HTMLElement
      probe.textContent = '100/100'
      probe.style.cssText = 'position:absolute;width:auto;visibility:hidden'
      e.parentElement!.append(probe)
      const need = probe.getBoundingClientRect().width
      probe.remove()
      return e.getBoundingClientRect().width >= need - 0.5
    }),
  )
  expect(fits).toEqual([true, true, true])
})

test('фильтр «только активные»: видно живое и упавшее, бронь и «системное» скрыты, счётчик — из всех', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const web = page.locator('[data-key="demo/web"]')
  const broken = page.locator('[data-key="demo/broken"]')
  const tunnel = page.locator('[data-key="demo/tunnel"]')
  // demo/broken должна быть упавшей; не полагаемся на порядок тестов — роняем сами, если ещё не упала
  if ((await broken.getByTestId('dot').getAttribute('aria-label')) !== 'crashed') await broken.getByTestId('toggle').click()
  await expect(broken.getByTestId('dot')).toHaveAttribute('aria-label', 'crashed', { timeout: 20000 })
  await web.getByTestId('toggle').click()
  await expect(web.getByTestId('dot')).toHaveAttribute('aria-label', RUNNING_BY_PORTER, { timeout: 20000 })

  const sw = onlyActive(page)
  await expect(sw).toHaveAttribute('aria-checked', 'false')
  await sw.click()
  await expect(sw).toHaveAttribute('aria-checked', 'true')
  await expect(web).toBeVisible()
  await expect(broken).toBeVisible()
  await expect(tunnel).toHaveCount(0)
  await expect(groupCount(page, /Демо/)).toHaveText('1/3')
  await expect(page.getByRole('button', { name: /system/ })).toHaveCount(0)
  // Headings are drawn in caps over a hidden copy in the original casing: the visible one carries the name as its title
  await expect(page.getByTitle('outside the registry', { exact: true })).toBeVisible()
  // ↓ ходит только по видимым строкам: после demo/web — сразу demo/broken, бронь пропущена
  await page.locator('body').press('ArrowDown')
  await expect(web).toHaveAttribute('data-selected', 'true')
  await page.locator('body').press('ArrowDown')
  await expect(broken).toHaveAttribute('data-selected', 'true')

  await sw.click()
  await expect(sw).toHaveAttribute('aria-checked', 'false')
  await expect(tunnel).toBeVisible()
  await expect(page.getByRole('button', { name: /system/ })).toBeVisible()
  await web.getByTestId('toggle').click()
  await expect(web.getByTestId('toggle')).toHaveAttribute('aria-label', 'start demo/web', { timeout: 20000 })
})

test('фильтр переживает перезагрузку; клавиша A — по коду клавиши, с модификатором не срабатывает', async ({ page }) => {
  await page.goto('/')
  const sw = onlyActive(page)
  await expect(sw).toHaveAttribute('aria-checked', 'false')
  // Русская раскладка: клавиша A даёт «ф»
  await pressCode(page, 'ф', 'KeyA')
  await expect(sw).toHaveAttribute('aria-checked', 'true')
  await expect(page.getByRole('button', { name: /system/ })).toHaveCount(0)
  await page.reload()
  await expect(sw).toHaveAttribute('aria-checked', 'true')
  await expect(page.getByRole('button', { name: /system/ })).toHaveCount(0)
  // ⌥A не переключает: следующее нажатие без модификатора выключает, а не включает обратно
  await pressCode(page, 'å', 'KeyA', true)
  await pressCode(page, 'ф', 'KeyA')
  await expect(sw).toHaveAttribute('aria-checked', 'false')
  await page.reload()
  await expect(sw).toHaveAttribute('aria-checked', 'false')
  await expect(page.getByRole('button', { name: /system/ })).toBeVisible()
})

test('переключатель фильтра не перехватывает щелчки по заголовку первой группы', async ({ page }) => {
  await page.goto('/')
  const header = page.getByRole('button', { name: /Демо/ })
  await expect(header).toBeVisible()
  // Верхний левый угол заголовка — прямо под переключателем: туда попадала его расширенная зона щелчка
  const hits = await header.evaluate((el) => {
    const r = el.getBoundingClientRect()
    return [[4, 1], [10, 2], [20, 3], [40, 4]].map(([dx, dy]) => el.contains(document.elementFromPoint(r.left + dx, r.top + dy)))
  })
  expect(hits).toEqual([true, true, true, true])
})

test('под фильтром пустая группа «вне реестра» скрыта, без фильтра — видна', async ({ page, request }) => {
  // Подменяем только поток снимков: тот же снимок, но без записей «вне реестра». Настоящий демон не трогаем
  const snap = { ...(await (await request.get('/api/snapshot')).json()), foreign: [] }
  await page.route(
    (u) => u.pathname === '/api/events' && !u.searchParams.has('log'),
    (route) => route.fulfill({ status: 200, headers: { 'content-type': 'text/event-stream' }, body: `event: snapshot\ndata: ${JSON.stringify(snap)}\n\n` }),
  )
  await page.goto('/')
  const foreign = page.getByTestId('group-header').filter({ has: page.getByTitle('outside the registry', { exact: true }) })
  await expect(foreign).toBeVisible()
  await expect(foreign.getByTestId('group-count')).toHaveText('0/0')
  const sw = onlyActive(page)
  await sw.click()
  await expect(sw).toHaveAttribute('aria-checked', 'true')
  await expect(foreign).toHaveCount(0)
  await sw.click()
  await expect(sw).toHaveAttribute('aria-checked', 'false')
  await expect(foreign).toBeVisible()
})

test('⌘K выбирает службу, скрытую фильтром, — фильтр выключается и строка видна', async ({ page }) => {
  await page.goto('/')
  const sw = onlyActive(page)
  await sw.click()
  await expect(sw).toHaveAttribute('aria-checked', 'true')
  const tunnel = page.locator('[data-key="demo/tunnel"]')
  await expect(tunnel).toHaveCount(0)
  // ⌘K on macOS, Ctrl+K on Windows and Linux, as Playwright's ControlOrMeta picks by the host (lib/platform.ts)
  await page.locator('body').press('ControlOrMeta+k')
  await page.getByPlaceholder('port, service, pid…').fill('tunnel')
  await page.getByRole('option', { name: /demo\/tunnel/ }).click()
  await expect(sw).toHaveAttribute('aria-checked', 'false')
  await expect(tunnel).toBeVisible()
  await expect(tunnel).toHaveAttribute('data-selected', 'true')
})

test('номер порта живой службы — ссылка на неё; щелчок и Enter не выбирают строку; у брони и упавшей — текст', async ({ page, context }) => {
  // Внешние страницы не открываем: адрес фикстуры отвечает подменой, вкладку проверяем и закрываем
  await context.route('http://localhost:7722/**', (route) => route.fulfill({ status: 200, body: 'ok' }))
  await page.goto('/')
  await expand(page, /Демо/)
  const web = page.locator('[data-key="demo/web"]')
  const tunnel = page.locator('[data-key="demo/tunnel"]')
  const broken = page.locator('[data-key="demo/broken"]')
  if ((await broken.getByTestId('dot').getAttribute('aria-label')) !== 'crashed') await broken.getByTestId('toggle').click()
  await expect(broken.getByTestId('dot')).toHaveAttribute('aria-label', 'crashed', { timeout: 20000 })
  await expect(web.getByTestId('toggle')).toHaveAttribute('aria-label', 'start demo/web')
  // Остановленная служба — номер без ссылки
  await expect(web.getByRole('link')).toHaveCount(0)

  // Только demo/web — своя фикстура: запускаем и в конце останавливаем
  await web.getByTestId('toggle').click()
  await expect(web.getByTestId('dot')).toHaveAttribute('aria-label', RUNNING_BY_PORTER, { timeout: 20000 })
  const link = web.getByRole('link', { name: '7722' })
  await expect(link).toHaveAttribute('href', 'http://localhost:7722')
  await expect(link).toHaveAttribute('target', '_blank')
  await expect(link).toHaveAttribute('rel', 'noopener noreferrer')
  await expect(tunnel.getByRole('link')).toHaveCount(0)
  await expect(broken.getByRole('link')).toHaveCount(0)
  await expect(tunnel.getByText('7723', { exact: true })).toBeVisible()
  // Ячейка порта прежней ширины: номер-ссылка не сдвигает описание
  const descLeft = (row: typeof web) => row.getByTestId('desc').evaluate((el) => Math.round(el.getBoundingClientRect().left))
  expect(await descLeft(web)).toBe(await descLeft(tunnel))
  // Номер-ссылка стоит ровно там, где простой номер соседней строки, и не шире ячейки порта
  const linkBox = (await link.boundingBox())!
  const plainBox = (await tunnel.getByText('7723', { exact: true }).boundingBox())!
  expect(Math.round(linkBox.x)).toBe(Math.round(plainBox.x))
  expect(linkBox.width).toBeLessThanOrEqual(40)

  // Выбрана бронь (у неё нет лога); щелчок по ссылке открывает вкладку и не трогает выбор
  await tunnel.click()
  await expect(tunnel).toHaveAttribute('data-selected', 'true')
  const opened = async (act: () => Promise<void>) => {
    const popup = context.waitForEvent('page', { timeout: 5000 })
    await act()
    const tab = await popup
    await tab.waitForURL('http://localhost:7722/')
    await tab.close()
  }
  await opened(() => link.click())
  await expect(tunnel).toHaveAttribute('data-selected', 'true')
  await expect(web).not.toHaveAttribute('data-selected', 'true')
  await expect(page.getByTestId('log')).toHaveCount(0)
  // После щелчка мышью фокус не остаётся на ссылке: следующий Enter — снова «лог выбранной», а не повторное открытие
  await expect(link).not.toBeFocused()
  // С клавиатуры: настоящий Tab от предыдущего фокусируемого (заголовок группы — demo/web первая строка),
  // Enter открывает ссылку, а не «Enter — лог выбранной»
  await page.getByRole('button', { name: /Демо/ }).focus()
  await page.keyboard.press('Tab')
  await expect(link).toBeFocused()
  await opened(() => page.keyboard.press('Enter'))
  await expect(tunnel).toHaveAttribute('data-selected', 'true')
  await expect(page.getByTestId('log')).toHaveCount(0)

  // Системное: сам porter под тестами — процесс, его номер — ссылка (не щёлкаем)
  await expand(page, /system/)
  await expect(page.locator('a[href="http://localhost:7725"]')).toHaveCount(1)

  await web.getByTestId('toggle').click()
  await expect(web.getByTestId('toggle')).toHaveAttribute('aria-label', 'start demo/web', { timeout: 20000 })
  await expect(web.getByRole('link')).toHaveCount(0)
})

// Длинное описание брони 7723 — из e2e-реестра (tests/fixtures/e2e-registry.yaml)
// T15 step 3: the CPU/RAM cells narrow the description, and the long one wraps into more lines (5 with Inter at
// 320 px). A click at the centre of an even number of lines lands on a line boundary, where Chromium keeps a drag
// selection (spec open question 6), so description clicks go to a fixed point of the first line
const FIRST_LINE = { position: { x: 10, y: 9 } }
const LONG_TITLE = 'туннель cloudflared: показывает демо-стенд клиенту по внешнему адресу, бронь без команды запуска'

// Положение индикаторов строки относительно её верха: x — от окна, y — от верхнего края строки
const geometry = (row: ReturnType<Page['locator']>) =>
  row.evaluate((el) => {
    const top = el.getBoundingClientRect().top
    const at = (e: Element) => e.getBoundingClientRect()
    const dot = at(el.querySelector('[data-testid="dot"]')!)
    const port = at(el.children[2])
    const toggle = at(el.querySelector('[data-testid="toggle"]')!)
    const desc = at(el.querySelector('[data-testid="desc"]')!)
    const r = Math.round
    return {
      dotLeft: r(dot.left), dotTop: r(dot.top - top),
      portLeft: r(port.left), portTop: r(port.top - top),
      toggleRight: r(toggle.right), toggleTop: r(toggle.top - top),
      descLeft: r(desc.left), descTop: r(desc.top - top),
    }
  })

test('описание: обрезано, полный текст в title; щелчок разворачивает строку вниз, индикаторы на местах; повторный — сворачивает', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const web = page.locator('[data-key="demo/web"]')
  const tunnel = page.locator('[data-key="demo/tunnel"]')
  const desc = tunnel.getByTestId('desc')
  await expect(desc).toHaveAttribute('title', LONG_TITLE)
  await expect(desc).toHaveText(LONG_TITLE)
  await expect(desc).toHaveAttribute('aria-expanded', 'false')
  expect(await desc.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true)
  expect((await tunnel.boundingBox())?.height).toBe(20)
  const topBefore = (await tunnel.boundingBox())!.y
  const neighbour = await geometry(web)
  expect(await geometry(tunnel)).toEqual(neighbour)

  await desc.click(FIRST_LINE)
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
  // Строка растёт вниз: верх на месте, текст переносится и помещается по ширине
  expect((await tunnel.boundingBox())!.height).toBeGreaterThan(20)
  expect((await tunnel.boundingBox())!.y).toBe(topBefore)
  expect(await desc.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true)
  // Шаг строк описания — те же 19 px, что у свёрнутой строки: строка = линия 1 px + целое число строк по 19.
  // Within 0.1 px: the text is trimmed to its fractional cap height (cap-line, index.css), and the layout rounds to 1/64 px
  expect(await desc.evaluate((el) => getComputedStyle(el).lineHeight)).toBe('19px')
  const lines = ((await tunnel.boundingBox())!.height - 1) / 19
  expect(Math.abs(lines - Math.round(lines))).toBeLessThan(0.1 / 19)
  // Точка, порт и кнопка остаются на первой строке, по тем же x, что у соседней
  expect(await geometry(tunnel)).toEqual(neighbour)
  // Щелчок по описанию — и щелчок по строке: бронь выбрана (лога у неё нет)
  await expect(tunnel).toHaveAttribute('data-selected', 'true')
  await expect(page.getByTestId('log')).toHaveCount(0)
  // Мышь не оставляет фокус на описании: следующий Enter — снова «лог выбранной»
  await expect(desc).not.toBeFocused()

  // Вторая строка (длинное описание процесса demo/broken) разворачивается независимо; у процесса щелчок открывает и лог
  const broken = page.locator('[data-key="demo/broken"]')
  const brokenDesc = broken.getByTestId('desc')
  await brokenDesc.click(FIRST_LINE)
  await expect(brokenDesc).toHaveAttribute('aria-expanded', 'true')
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
  await expect(broken).toHaveAttribute('data-selected', 'true')
  await expect(page.getByTestId('log')).toBeVisible()
  expect((await tunnel.boundingBox())!.height).toBeGreaterThan(20)

  await desc.click(FIRST_LINE)
  await expect(desc).toHaveAttribute('aria-expanded', 'false')
  expect((await tunnel.boundingBox())?.height).toBe(20)
  await expect(brokenDesc).toHaveAttribute('aria-expanded', 'true')
})

test('описание с клавиатуры: Tab до него, Enter и Space переключают ровно один раз', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const web = page.locator('[data-key="demo/web"]')
  const tunnel = page.locator('[data-key="demo/tunnel"]')
  const desc = tunnel.getByTestId('desc')
  // Порядок Tab в строке брони: номер — текст, значит сразу описание (после кнопки предыдущей строки)
  await web.getByTestId('toggle').focus()
  await page.keyboard.press('Tab')
  await expect(desc).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
  await expect(tunnel).toHaveAttribute('data-selected', 'true')
  // Фокус с клавиатуры остаётся: Space сворачивает обратно
  await expect(desc).toBeFocused()
  await page.keyboard.press('Space')
  await expect(desc).toHaveAttribute('aria-expanded', 'false')
  // Enter на описании процесса (demo/broken): лог открыт, разворот — ровно один (двойное срабатывание вернуло бы «false»)
  const broken = page.locator('[data-key="demo/broken"]')
  const brokenDesc = broken.getByTestId('desc')
  await brokenDesc.focus()
  await page.keyboard.press('Enter')
  await expect(brokenDesc).toHaveAttribute('aria-expanded', 'true')
  await expect(page.getByTestId('log')).toBeVisible()
  await expect(broken).toHaveAttribute('data-selected', 'true')
})

// Сузить окно так, чтобы колонка описания строки стала на 20 px уже её текста
// (колонка 1fr: от левого края описания до ячейки кнопки 20 px минус зазор 4 px)
async function squeeze(page: Page, row: ReturnType<Page['locator']>) {
  const need = await row.getByTestId('desc').evaluate((el) => el.scrollWidth)
  const col = await row.evaluate((el) => {
    // T15 step 3: the CPU/RAM cells stand between the description and the button, so the description column ends
    // one gap before them, not before the button. Style B put the ":" cell before the description (children[4])
    const d = el.querySelector('[data-testid="desc"]')!.getBoundingClientRect()
    const u = el.querySelector('[data-testid="cpu"]')!.parentElement!.getBoundingClientRect()
    return u.left - 4 - d.left
  })
  await page.setViewportSize({ width: 320 - Math.ceil(col - need) - 20, height: 800 })
}

test('описание строк «системное» тоже разворачивается; полный текст в title', async ({ page }) => {
  await page.goto('/')
  await expand(page, /system/)
  // Сам porter под тестами — своя строка; чужие строки не трогаем. Его команда может и влезать — сужаем окно
  const row = page.locator('[data-port="7725"]')
  const desc = row.getByTestId('desc')
  await squeeze(page, row)
  await expect(desc).toHaveAttribute('aria-expanded', 'false')
  expect(await desc.getAttribute('title')).toBe(await desc.textContent())
  expect((await row.boundingBox())?.height).toBe(20)
  await desc.click(FIRST_LINE)
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
  expect(await desc.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true)
  await desc.click(FIRST_LINE)
  await expect(desc).toHaveAttribute('aria-expanded', 'false')
  expect((await row.boundingBox())?.height).toBe(20)
})

test('раскрытая группа помнит своё состояние, пока фильтр её прячет', async ({ page }) => {
  // Поток снимков настоящий и открытый (интерфейс онлайн), но в странице каждый снимок переписан: все службы «стоит» —
  // группа неактивна, свёрнута по умолчанию и под фильтром скрыта целиком. Настоящий демон и его службы не трогаем
  await page.addInitScript(() => {
    const add = EventSource.prototype.addEventListener
    EventSource.prototype.addEventListener = function (this: EventSource, type: string, fn: EventListenerOrEventListenerObject, opts?: boolean | AddEventListenerOptions) {
      if (type !== 'snapshot' || typeof fn !== 'function') return add.call(this, type, fn, opts)
      return add.call(this, type, (e: Event) => {
        const snap = JSON.parse((e as MessageEvent).data)
        snap.services = snap.services.map((s: { status: string; problem?: string }) => ({ ...s, status: 'stopped', problem: undefined }))
        fn.call(this, new MessageEvent('snapshot', { data: JSON.stringify(snap) }))
      }, opts)
    } as typeof EventSource.prototype.addEventListener
  })
  await page.goto('/')
  const group = page.getByRole('button', { name: /Демо/ })
  await expect(page.getByRole('status').filter({ hasText: 'daemon unavailable' })).toHaveCount(0)
  await expect(group).toHaveAttribute('aria-expanded', 'false')
  await group.click()
  await expect(group).toHaveAttribute('aria-expanded', 'true')
  const sw = onlyActive(page)
  await sw.click()
  await expect(sw).toHaveAttribute('aria-checked', 'true')
  await expect(group).toHaveCount(0)
  await sw.click()
  await expect(sw).toHaveAttribute('aria-checked', 'false')
  await expect(group).toHaveAttribute('aria-expanded', 'true')
  await expect(page.locator('[data-key="demo/web"]')).toBeVisible()
  await expect(page.getByRole('status').filter({ hasText: 'daemon unavailable' })).toHaveCount(0)
})

test('короткое описание — не переключатель: щелчок по тексту и справа от него — обычный щелчок по строке', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const web = page.locator('[data-key="demo/web"]')
  const desc = web.getByTestId('desc')
  await expect(desc).toHaveText('http-сервер')
  // Не обрезано — нечего разворачивать: ни aria-expanded, ни кнопки, ни остановки Tab
  await expect(desc).not.toHaveAttribute('aria-expanded')
  await expect(web.getByRole('button', { name: 'http-сервер' })).toHaveCount(0)
  await desc.click(FIRST_LINE)
  await expect(web).toHaveAttribute('data-selected', 'true')
  await expect(page.getByTestId('log')).toBeVisible()
  await expect(desc).not.toHaveAttribute('aria-expanded')
  expect((await web.boundingBox())?.height).toBe(20)
  // Зона описания — сам текст: пустое место справа от него принадлежит строке
  const d = (await desc.boundingBox())!
  const t = (await web.getByTestId('toggle').boundingBox())!
  expect(t.x - (d.x + d.width)).toBeGreaterThan(20)
  const hit = await web.evaluate((el, [x, y]) => document.elementFromPoint(x, y) === el, [(d.x + d.width + t.x) / 2, d.y + d.height / 2])
  expect(hit).toBe(true)
})

test('описание становится переключателем, только когда обрезано: сузили окно — разворачивается, вернули — сворачивается в текст', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const web = page.locator('[data-key="demo/web"]')
  const desc = web.getByTestId('desc')
  await expect(desc).not.toHaveAttribute('aria-expanded')
  await squeeze(page, web)
  await expect(desc).toHaveAttribute('aria-expanded', 'false')
  expect(await desc.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true)
  await desc.click(FIRST_LINE)
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
  expect((await web.boundingBox())!.height).toBeGreaterThan(20)
  // Вернули ширину: развёрнутое остаётся переключателем, пока его не свернут; свёрнутое и целое — снова просто текст
  await page.setViewportSize({ width: 320, height: 800 })
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
  await desc.click(FIRST_LINE)
  await expect(desc).not.toHaveAttribute('aria-expanded')
  expect((await web.boundingBox())?.height).toBe(20)
})

test('развёрнутый текст можно выделить: выделение протяжкой не сворачивает описание; двойной щелчок — как два щелчка', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const desc = page.locator('[data-key="demo/tunnel"]').getByTestId('desc')
  await desc.click(FIRST_LINE)
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
  const b = (await desc.boundingBox())!
  await page.mouse.move(b.x + 2, b.y + 9)
  await page.mouse.down()
  // T15 step 3: the description column is narrower by the CPU/RAM cells; the drag ends inside it, as before
  await page.mouse.move(b.x + Math.min(150, b.width - 4), b.y + 9, { steps: 5 })
  await page.mouse.up()
  expect(await page.evaluate(() => getSelection()?.toString().length ?? 0)).toBeGreaterThan(5)
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
  // Обычный щелчок сворачивает; двойной (выделить слово) — один разворот от первого щелчка, второй не сворачивает
  // T15 step 3: the click goes to the last line, outside the selection made on the first (it used to be the centre)
  await desc.click({ position: { x: 10, y: b.height - 9 } })
  await expect(desc).toHaveAttribute('aria-expanded', 'false')
  await desc.dblclick()
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
})

// demo/broken падает сразу после старта — безопасная «активная» строка; роняем, если ещё не упала
async function crashBroken(page: Page) {
  const broken = page.locator('[data-key="demo/broken"]')
  await expand(page, /Демо/)
  if ((await broken.getByTestId('dot').getAttribute('aria-label')) !== 'crashed') await broken.getByTestId('toggle').click()
  await expect(broken.getByTestId('dot')).toHaveAttribute('aria-label', 'crashed', { timeout: 20000 })
}

// Chrome оставляет фокус на кнопке после щелчка мышью. Enter — «лог выбранной строки», а не повторное нажатие
// кнопки, щёлкнутой раньше: page.keyboard шлёт клавиши в сфокусированный элемент, как настоящая клавиатура
test('Enter после щелчка мышью по ▶ — лог выбранной строки, а не нажатие ■', async ({ page }) => {
  const actions: string[] = []
  page.on('request', (r) => {
    if (r.method() === 'POST' && /\/api\/(start|stop)/.test(r.url())) actions.push(r.url())
  })
  await page.goto('/')
  await expand(page, /Демо/)
  const web = page.locator('[data-key="demo/web"]')
  const toggle = web.getByTestId('toggle')
  const log = page.getByTestId('log')
  // Только demo/web — своя фикстура: запускаем мышью и в конце останавливаем
  await expect(toggle).toHaveAttribute('aria-label', 'start demo/web')
  await toggle.click()
  await expect(web.getByTestId('dot')).toHaveAttribute('aria-label', RUNNING_BY_PORTER, { timeout: 20000 })
  await expect(toggle).toHaveAttribute('aria-label', 'stop demo/web')
  expect(actions).toHaveLength(1)
  await page.keyboard.press('ArrowDown')
  await expect(web).toHaveAttribute('data-selected', 'true')
  await page.keyboard.press('Enter')
  await expect(log).toBeVisible()
  await expect(log).toContainText('demo/web')
  // ■ не нажат: запроса остановки не было, служба работает
  expect(actions).toHaveLength(1)
  await expect(web.getByTestId('dot')).toHaveAttribute('aria-label', RUNNING_BY_PORTER)
  await expect(toggle).toHaveAttribute('aria-label', 'stop demo/web')
  await toggle.click()
  await expect(toggle).toHaveAttribute('aria-label', 'start demo/web', { timeout: 20000 })
})

test('Enter после щелчка мышью по заголовку группы — лог выбранной строки, группа не сворачивается', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const group = page.getByRole('button', { name: /Демо/ })
  const web = page.locator('[data-key="demo/web"]')
  await group.click()
  await expect(group).toHaveAttribute('aria-expanded', 'false')
  // ↓ выбирает demo/web в свёрнутой группе — группа раскрывается
  await page.keyboard.press('ArrowDown')
  await expect(web).toHaveAttribute('data-selected', 'true')
  await expect(group).toHaveAttribute('aria-expanded', 'true')
  await page.keyboard.press('Enter')
  await expect(page.getByTestId('log')).toContainText('demo/web')
  await expect(group).toHaveAttribute('aria-expanded', 'true')
})

test('↓ снимает фокус с кнопки, сфокусированной с клавиатуры: Enter — лог выбранной, а не нажатие заголовка', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const group = page.getByRole('button', { name: /Демо/ })
  // Фокус с клавиатуры (не щелчком): так он остаётся на кнопке и после отменённого диалога остановки
  await group.focus()
  await page.keyboard.press('ArrowDown')
  await expect(page.locator('[data-key="demo/web"]')).toHaveAttribute('data-selected', 'true')
  await expect(group).not.toBeFocused()
  await page.keyboard.press('Enter')
  await expect(page.getByTestId('log')).toContainText('demo/web')
  await expect(group).toHaveAttribute('aria-expanded', 'true')
})

test('Enter после щелчка мышью по переключателю фильтра — лог выбранной строки, фильтр не переключается', async ({ page }) => {
  await page.goto('/')
  await crashBroken(page)
  const sw = onlyActive(page)
  await sw.click()
  await expect(sw).toHaveAttribute('aria-checked', 'true')
  // Под фильтром видна только упавшая demo/broken (demo/web стоит)
  await page.keyboard.press('ArrowDown')
  await expect(page.locator('[data-key="demo/broken"]')).toHaveAttribute('data-selected', 'true')
  await page.keyboard.press('Enter')
  await expect(page.getByTestId('log')).toContainText('demo/broken')
  await expect(sw).toHaveAttribute('aria-checked', 'true')
})

test('под фильтром Enter не открывает лог строки, которую фильтр спрятал', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const web = page.locator('[data-key="demo/web"]')
  const log = page.getByTestId('log')
  // Только demo/web — своя фикстура: запускаем и останавливаем своей кнопкой (без диалога)
  await web.getByTestId('toggle').click()
  await expect(web.getByTestId('dot')).toHaveAttribute('aria-label', RUNNING_BY_PORTER, { timeout: 20000 })
  const sw = onlyActive(page)
  await sw.click()
  await expect(sw).toHaveAttribute('aria-checked', 'true')
  await page.keyboard.press('ArrowDown')
  await expect(web).toHaveAttribute('data-selected', 'true')
  await expect(log).toHaveCount(0)
  // Остановили — строка ушла из-под фильтра, но осталась выбранной
  await web.getByTestId('toggle').click()
  await expect(web).toHaveCount(0, { timeout: 20000 })
  await page.keyboard.press('Enter')
  // Выключение фильтра — следующий кадр после Enter: лог так и не открылся
  await sw.click()
  await expect(sw).toHaveAttribute('aria-checked', 'false')
  await expect(web).toHaveAttribute('data-selected', 'true')
  await expect(web.getByTestId('toggle')).toHaveAttribute('aria-label', 'start demo/web')
  await expect(log).toHaveCount(0)
})

test('под фильтром заголовок группы выключен: раскрыт принудительно и не ловит Tab', async ({ page }) => {
  await page.goto('/')
  await crashBroken(page)
  const group = page.getByRole('button', { name: /Демо/ })
  await expect(group).toBeEnabled()
  await expect(group).toHaveAttribute('aria-expanded', 'true')
  // Выключенный заголовок не приглушён: цвет и непрозрачность — как у раскрытой группы без фильтра
  const look = () => group.evaluate((el) => [getComputedStyle(el).color, getComputedStyle(el).opacity])
  const before = await look()
  const sw = onlyActive(page)
  await sw.click()
  await expect(sw).toHaveAttribute('aria-checked', 'true')
  await expect(group).toBeDisabled()
  await expect(group).toHaveAttribute('aria-expanded', 'true')
  expect(await look()).toEqual(before)
  await sw.click()
  await expect(sw).toHaveAttribute('aria-checked', 'false')
  await expect(group).toBeEnabled()
})

// Протянуть мышью по развёрнутому описанию — выделить кусок текста
async function dragSelect(page: Page, desc: ReturnType<Page['locator']>) {
  const b = (await desc.boundingBox())!
  await page.mouse.move(b.x + 2, b.y + 9)
  await page.mouse.down()
  // T15 step 3: the description column is narrower by the CPU/RAM cells; the drag ends inside it, as before
  await page.mouse.move(b.x + Math.min(150, b.width - 4), b.y + 9, { steps: 5 })
  await page.mouse.up()
  expect(await page.evaluate(() => getSelection()?.toString().length ?? 0)).toBeGreaterThan(5)
}

test('выделение протяжкой в описании не выбирает строку и не открывает лог', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const tunnel = page.locator('[data-key="demo/tunnel"]')
  const broken = page.locator('[data-key="demo/broken"]')
  const desc = broken.getByTestId('desc')
  const log = page.getByTestId('log')
  await desc.click(FIRST_LINE)
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
  await page.getByRole('button', { name: 'close log' }).click()
  await expect(log).toHaveCount(0)
  // Выбрана бронь (у неё нет лога): щелчок по её номеру — простому тексту
  await tunnel.getByText('7723', { exact: true }).click()
  await expect(tunnel).toHaveAttribute('data-selected', 'true')
  await dragSelect(page, desc)
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
  await expect(tunnel).toHaveAttribute('data-selected', 'true')
  await expect(broken).not.toHaveAttribute('data-selected', 'true')
  await expect(log).toHaveCount(0)
})

test('с клавиатуры описание переключается и при выделенном в нём тексте', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const desc = page.locator('[data-key="demo/tunnel"]').getByTestId('desc')
  await desc.click(FIRST_LINE)
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
  await dragSelect(page, desc)
  await desc.focus()
  await page.keyboard.press('Enter')
  await expect(desc).toHaveAttribute('aria-expanded', 'false')
})

test('развёрнутое описание после пересоздания строки сворачивается с клавиатуры без потери фокуса', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const tunnel = page.locator('[data-key="demo/tunnel"]')
  const desc = tunnel.getByTestId('desc')
  await desc.click(FIRST_LINE)
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
  // Бронь неактивна: фильтр прячет строку (React её размонтирует), выключение — создаёт заново развёрнутой
  const sw = onlyActive(page)
  await sw.click()
  await expect(tunnel).toHaveCount(0)
  await sw.click()
  await expect(desc).toHaveAttribute('aria-expanded', 'true')
  await desc.focus()
  await page.keyboard.press('Space')
  await expect(desc).toHaveAttribute('aria-expanded', 'false')
  await expect(desc).toBeFocused()
})

// T15: the stop confirmation's button is the destructive colour, as StopDialog asks. Before the fix the button's
// variant classes and the dialog's own were glued without merging, and bg-primary won (black in v0.1, amber in #335)
test('stop confirmation: the stop button is the destructive colour', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const web = page.locator('[data-key="demo/web"]')
  await expect(web.getByTestId('dot')).toHaveAttribute('aria-label', /./)
  // A listener the daemon did not start holds demo/web's port: stopping it asks first
  const holder = spawn(process.execPath, ['-e', "require('net').createServer((c) => c.destroy()).listen(7722, '127.0.0.1')"], { stdio: 'ignore' })
  try {
    await expect(web.getByTestId('toggle')).toHaveAttribute('aria-label', /demo\/web/)
    await expect.poll(() => web.getByTestId('dot').getAttribute('aria-label'), { timeout: 20000 }).not.toMatch(/^stopped$/)
    await web.getByTestId('toggle').click()
    const dialog = page.getByRole('alertdialog')
    await expect(dialog).toBeVisible()
    const action = dialog.getByRole('button').last()
    const destructive = await page.evaluate(() => {
      const probe = document.createElement('i')
      probe.style.color = 'var(--destructive)'
      document.body.append(probe)
      const c = getComputedStyle(probe).color
      probe.remove()
      return c
    })
    await expect.poll(() => action.evaluate((e) => getComputedStyle(e).backgroundColor)).toBe(destructive)
    // White text: the dark --primary-foreground of palette #335 on this red is 3.1:1, white is 5.2:1 (AA)
    expect(await action.evaluate((e) => getComputedStyle(e).color)).toBe('rgb(255, 255, 255)')
    // Author, 2026-12-04: the hover darkens (#9b340a, 7.3:1), it never fades (bg-destructive/80 was 3.8:1)
    const stop = await buttonColours(page, action)
    expect(stop.rest[0]).toBe('rgb(194, 65, 12)')
    expect(stop.hover[0]).toBe('rgb(155, 52, 10)')
    for (const [bg, fg] of [stop.rest, stop.hover]) expect(contrast(bg, fg)).toBeGreaterThanOrEqual(4.5)
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
  } finally {
    holder.kill()
  }
})

// T15 step 5: "started by porter / from outside" in the status label (the dot alone told them apart in v0.1)
test('the status label says who started a running service: porter or from outside', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const web = page.locator('[data-key="demo/web"]')
  const dot = web.getByTestId('dot')
  await expect(web.getByTestId('toggle')).toHaveAttribute('aria-label', 'start demo/web')
  await expect(web).not.toHaveAttribute('data-origin')
  await web.getByTestId('toggle').click()
  await expect(dot).toHaveAttribute('aria-label', RUNNING_BY_PORTER, { timeout: 20000 })
  await expect(web).toHaveAttribute('data-origin', 'porter')
  await web.getByTestId('toggle').click()
  await expect(web.getByTestId('toggle')).toHaveAttribute('aria-label', 'start demo/web', { timeout: 20000 })
  // Started by hand in the project's folder (the fixtures folder): the daemon calls it running-foreign, not conflict
  const cwd = fileURLToPath(new URL('../fixtures/', import.meta.url))
  const holder = spawn(process.execPath, ['-e', "require('net').createServer((c) => c.destroy()).listen(7722, '127.0.0.1')"], { stdio: 'ignore', cwd })
  try {
    await expect(dot).toHaveAttribute('aria-label', 'running · started outside porter', { timeout: 20000 })
    await expect(web).toHaveAttribute('data-origin', 'outside')
  } finally {
    holder.kill()
  }
  await expect(web).not.toHaveAttribute('data-origin', { timeout: 20000 })
})

// T15 step 6: registry editing in a shadcn Sheet — the five edit operations of the API, never a command, folder or
// environment (spec §7.8). Every change is undone through the same API, so the later tests see the fixture
const editApi = (request: import('@playwright/test').APIRequestContext, op: string, q: string) =>
  request.post(`/api/edit/${op}?${q}`, { headers: { 'X-Porter': '1' } })

test('edit sheet: E opens it on the selected service; title saved through the API; no command, folder or env field', async ({ page, request }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const tunnel = page.locator('[data-key="demo/tunnel"]')
  await tunnel.getByText('7723', { exact: true }).click()
  await expect(tunnel).toHaveAttribute('data-selected', 'true')
  await pressCode(page, 'у', 'KeyE')
  const sheet = page.getByRole('dialog', { name: 'Edit registry' })
  await expect(sheet).toBeVisible()
  await expect(sheet.getByRole('combobox', { name: 'Service' })).toContainText('demo/tunnel')
  await expect(sheet.getByLabel(/command|folder|environment|cwd|env/i)).toHaveCount(0)
  const title = sheet.getByLabel('Title', { exact: true }).first()
  await expect(title).toHaveValue(LONG_TITLE)
  const save = sheet.getByRole('button', { name: 'Save' })
  await expect(save).toBeDisabled()
  try {
    await title.fill('tunnel booking, edited')
    await save.click()
    await expect(sheet.getByTestId('edit-result')).toHaveText('saved')
    await page.keyboard.press('Escape')
    await expect(sheet).toHaveCount(0)
    await expect(tunnel.getByTestId('desc')).toHaveText('tunnel booking, edited')
    // A port outside 1–65535 cannot be saved
    await page.getByRole('button', { name: 'edit registry (E)' }).click()
    const port = sheet.getByLabel('Port')
    await port.fill('70000')
    await expect(sheet.getByText('a port is a number from 1 to 65535')).toBeVisible()
    await expect(save).toBeDisabled()
  } finally {
    expect(await (await editApi(request, 'service', `key=demo%2Ftunnel&title=${encodeURIComponent(LONG_TITLE)}`)).json()).toEqual({ ok: true })
  }
  await page.keyboard.press('Escape')
  await expect(tunnel.getByTestId('desc')).toHaveText(LONG_TITLE)
})

test('edit sheet: open an activity, release it; deleting asks first and Cancel changes nothing', async ({ page, request }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  await page.getByRole('button', { name: 'edit registry (E)' }).click()
  const sheet = page.getByRole('dialog', { name: 'Edit registry' })
  await expect(sheet.getByRole('combobox', { name: 'Project' })).toContainText('Демо')
  // The modal sheet hides the panel from the accessibility tree: the sub-group is found by its attribute
  const group = page.locator('[role="group"][data-activity="e2e-sheet"]')
  try {
    await sheet.getByLabel('Id').fill('e2e-sheet')
    await sheet.getByRole('form', { name: 'Open an activity' }).getByLabel('Title').fill('sheet stand')
    await sheet.getByRole('button', { name: 'Open', exact: true }).click()
    await expect(sheet.getByTestId('edit-result')).toHaveText('saved')
    await expect(sheet.locator('[data-activity="e2e-sheet"]')).toBeVisible()
    await expect(group).toHaveCount(1)
    // Release archives the activity for good: it asks first, and Cancel keeps it
    await sheet.getByRole('button', { name: 'release sheet stand' }).click()
    const ask = page.getByRole('alertdialog')
    await expect(ask).toContainText('Release sheet stand?')
    await expect(ask).toContainText('archive')
    await ask.getByRole('button', { name: 'Cancel' }).click()
    await expect(ask).toHaveCount(0)
    await expect(sheet.locator('[data-activity="e2e-sheet"]')).toBeVisible()
    await sheet.getByRole('button', { name: 'release sheet stand' }).click()
    await ask.getByRole('button', { name: 'Release' }).click()
    await expect(sheet.locator('[data-activity="e2e-sheet"]')).toHaveCount(0)
    await expect(group).toHaveCount(0)
  } finally {
    await editApi(request, 'release', 'project=demo&activity=e2e-sheet')
  }
  // An id that is not lowercase-with-dashes cannot be sent
  await sheet.getByLabel('Id').fill('Bad Id')
  await expect(sheet.getByRole('button', { name: 'Open', exact: true })).toBeDisabled()

  await sheet.getByRole('button', { name: 'Delete service' }).click()
  const confirm = page.getByRole('alertdialog')
  await expect(confirm).toContainText(/Delete demo\/\w+\?/)
  await confirm.getByRole('button', { name: 'Cancel' }).click()
  await expect(confirm).toHaveCount(0)
  await page.keyboard.press('Escape')
  await expect(page.locator('[data-testid="row"][data-key^="demo/"]')).toHaveCount(3)
})

// T15 review: after "Delete project" the sheet moves to a project that exists, not the deleted one. The fixture has
// one project and the API cannot add one, so the stream and the delete are faked; the real registry is untouched
test('edit sheet: after a project is deleted, the sheet shows one that exists', async ({ page, request }) => {
  const real = await (await request.get('/api/snapshot')).json()
  const web = real.services.find((s: { key: string }) => s.key === 'demo/web')
  const extra = {
    ...real,
    services: [...real.services, { ...web, key: 'extra/site', project: 'extra', projectTitle: 'Extra', service: 'site', title: 'extra site', port: 7726, status: 'stopped', pid: undefined }],
    projects: [...real.projects, { id: 'extra', blocks: [] }],
  }
  let deleted = false
  // The snapshot stream is a stand-in that stays open and sends what the test gives it (a fulfilled route would end
  // the stream, and the panel would go offline between reconnects); the log streams stay real
  await page.addInitScript((first) => {
    const Real = window.EventSource
    const w = window as unknown as { __emit: (s: unknown) => void; EventSource: unknown }
    let stream: EventTarget | undefined
    w.__emit = (snap) => stream?.dispatchEvent(new MessageEvent('snapshot', { data: JSON.stringify(snap) }))
    const Fake = function (url: string | URL, init?: EventSourceInit) {
      if (String(url).includes('log=')) return new Real(url, init)
      const t = Object.assign(new EventTarget(), { readyState: 1, close: () => {} })
      stream = t
      setTimeout(() => (t.dispatchEvent(new Event('open')), w.__emit(first)), 0)
      return t
    }
    w.EventSource = Object.assign(Fake, { CONNECTING: 0, OPEN: 1, CLOSED: 2 })
  }, extra)
  await page.route((u) => u.pathname === '/api/edit/delete-project', (route) => {
    deleted = route.request().url().includes('project=extra')
    return route.fulfill({ status: 200, contentType: 'application/json', body: '{"ok":true}' })
  })
  try {
    await page.goto('/')
    await expect(page.getByRole('button', { name: /Extra/ })).toBeVisible()
    await page.getByRole('button', { name: 'edit registry (E)' }).click()
    const sheet = page.getByRole('dialog', { name: 'Edit registry' })
    const project = sheet.getByRole('combobox', { name: 'Project' })
    await project.click()
    await page.getByRole('option', { name: 'Extra' }).click()
    await expect(project).toContainText('Extra')
    await sheet.getByRole('button', { name: 'Delete project' }).click()
    await page.getByRole('alertdialog').getByRole('button', { name: 'Delete' }).click()
    await expect.poll(() => deleted).toBe(true)
    // The daemon would publish the registry without the project before it answers
    await page.evaluate((snap) => (window as unknown as { __emit: (s: unknown) => void }).__emit(snap), real)
    await expect(project).toContainText('Демо')
    await expect(sheet.getByRole('combobox', { name: 'Service' })).toContainText('demo/')
  } finally {
    await page.unrouteAll({ behavior: 'ignoreErrors' })
  }
})

// Author, 2026-12-04: the main button has white text on a darker Yellow Orange (#946521, 5.1:1), and its hover
// darkens (#7a5722, 6.5:1); a disabled one keeps its white text, only faded as shadcn fades it
test('main button: white text, AA at rest and on hover, which darkens', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('button', { name: 'edit registry (E)' }).click()
  const sheet = page.getByRole('dialog', { name: 'Edit registry' })
  const save = sheet.getByRole('button', { name: 'Save' })
  await expect(save).toBeDisabled()
  expect(await save.evaluate((e) => getComputedStyle(e).color)).toBe('rgb(255, 255, 255)')
  // A change makes it enabled; it is never saved
  const title = sheet.getByLabel('Title', { exact: true }).first()
  await title.fill(`${await title.inputValue()} (unsaved)`)
  await expect(save).toBeEnabled()
  const main = await buttonColours(page, save)
  expect(main.rest).toEqual(['rgb(148, 101, 33)', 'rgb(255, 255, 255)'])
  expect(main.hover).toEqual(['rgb(122, 87, 34)', 'rgb(255, 255, 255)'])
  for (const [bg, fg] of [main.rest, main.hover]) expect(contrast(bg, fg)).toBeGreaterThanOrEqual(4.5)
  await page.keyboard.press('Escape')
  await expect(sheet).toHaveCount(0)
})

// Author, 2026-12-04: a "?" in the header opens a legend of the panel's marks and keys. Its marks are the rows' own
// components, so a legend mark looks exactly like the row's
test('legend: "?" opens it by click and from the keyboard, Esc closes; its marks are the rows\' marks', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const open = page.getByRole('button', { name: 'legend: what the marks and keys mean' })
  await open.click()
  const legend = page.getByRole('dialog', { name: 'Legend' })
  await expect(legend).toBeVisible()
  for (const text of ['running · started by porter', 'running · started outside porter', 'stopped', 'crashed', 'port held by another process', 'outside the registry', 'system', process.platform === 'darwin' ? '⌘K' : 'Ctrl K', 'Enter']) {
    await expect(legend.getByText(text, { exact: true }).first()).toBeVisible()
  }
  // It fits the 320 px column
  const box = (await legend.boundingBox())!
  expect(box.x).toBeGreaterThanOrEqual(0)
  expect(box.x + box.width).toBeLessThanOrEqual(320)
  // The same mark as a stopped row: same component, same computed look
  const look = (l: ReturnType<Page['locator']>) => l.evaluate((e) => {
    const c = getComputedStyle(e)
    return [c.width, c.height, c.backgroundColor, c.boxShadow, c.borderRadius].join(' | ')
  })
  const stoppedRow = page.locator('[data-key="demo/web"]').getByTestId('dot')
  await expect(stoppedRow).toHaveAttribute('data-status', 'stopped')
  const stoppedLook = await look(stoppedRow)
  await expect.poll(() => look(legend.locator('[data-testid="dot"][data-status="stopped"]').first())).toBe(stoppedLook)
  const crashedLegend = await look(legend.locator('[data-testid="dot"][data-status="crashed"]').first())
  await page.keyboard.press('Escape')
  await expect(legend).toHaveCount(0)
  await expect(open).toBeFocused()
  const broken = page.locator('[data-key="demo/broken"]')
  if ((await broken.getByTestId('dot').getAttribute('data-status')) !== 'crashed') await broken.getByTestId('toggle').click()
  await expect(broken.getByTestId('dot')).toHaveAttribute('data-status', 'crashed', { timeout: 20000 })
  // The dot animates its change of colour: compare once it settles
  await expect.poll(() => look(broken.getByTestId('dot'))).toBe(crashedLegend)
  // From the keyboard: Enter on the focused button opens it, Esc closes it
  await open.focus()
  await page.keyboard.press('Enter')
  await expect(legend).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(legend).toHaveCount(0)
})

// ---------------------------------------------------------------- variant B "Orbitron geometry" (author, 2026-12-05)

// A token's computed colour, through a probe element
const token = (page: Page, name: string) => page.evaluate((n) => {
  const probe = document.createElement('i')
  probe.style.color = `var(${n})`
  document.body.append(probe)
  const c = getComputedStyle(probe).color
  probe.remove()
  return c
}, name)

// An overlay's frame: radius, border and shadow, as computed
const frame = (l: ReturnType<Page['locator']>) => l.evaluate((e) => {
  const c = getComputedStyle(e)
  return { radius: c.borderTopLeftRadius, border: c.borderTopColor, borderWidth: c.borderTopWidth, shadow: c.boxShadow }
})

// The colours of a clip of the page, read back through a canvas: [r, g, b] for each pixel, row by row
async function pixels(page: Page, clip: { x: number; y: number; width: number; height: number }) {
  const png = (await page.screenshot({ clip })).toString('base64')
  return page.evaluate(async ({ png, w, h }) => {
    const img = new Image()
    img.src = `data:image/png;base64,${png}`
    await img.decode()
    const canvas = document.createElement('canvas')
    canvas.width = w
    canvas.height = h
    const ctx = canvas.getContext('2d')!
    ctx.drawImage(img, 0, 0)
    const d = ctx.getImageData(0, 0, w, h).data
    return Array.from({ length: h }, (_, y) => Array.from({ length: w }, (_, x) => [d[(y * w + x) * 4], d[(y * w + x) * 4 + 1], d[(y * w + x) * 4 + 2]]))
  }, { png, w: clip.width, h: clip.height })
}
// Vandyke Red #82241f, give or take antialiasing
const isAccent = ([r, g, b]: number[]) => r > 100 && r < 160 && g < 80 && b < 80

// One corner radius (the wordmark's construction): 2 px for every control and overlay, the shadcn sm…4xl scale collapsed
// to it; the port strip's cells 1 px, 2 px apart. Overlays carry the light border of the rest of the UI, no shadow and
// no dark outline (author's correction 2)
test('radius: one 2 px token for controls and overlays; strip cells 1 px, 2 px apart; overlays have the light border', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const border = await token(page, '--border')
  expect(border).toBe('rgb(208, 203, 193)')
  expect(await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--radius').trim())).toBe('2px')
  for (const l of [
    page.locator('[data-key="demo/web"]').getByTestId('toggle'),
    page.getByRole('button', { name: 'edit registry (E)' }),
    onlyActive(page),
  ]) expect((await frame(l)).radius).toBe('2px')
  const strip = page.getByTestId('port-strip')
  expect(await strip.evaluate((e) => getComputedStyle(e).columnGap)).toBe('2px')
  expect((await frame(strip.locator('[data-strip-port]').first())).radius).toBe('1px')

  const overlay = async (l: ReturnType<Page['locator']>, side: 'top' | 'left' = 'top') => {
    await expect(l).toBeVisible()
    const f = await l.evaluate((e, s) => {
      const c = getComputedStyle(e)
      return { radius: c.borderTopLeftRadius, border: s === 'top' ? c.borderTopColor : c.borderLeftColor, width: s === 'top' ? c.borderTopWidth : c.borderLeftWidth, shadow: c.boxShadow }
    }, side)
    expect(f.border, 'the light border token, never ink').toBe(border)
    expect(f.width).toBe('1px')
    expect(f.shadow).toBe('none')
    return f
  }
  // Legend
  await page.getByRole('button', { name: 'legend: what the marks and keys mean' }).click()
  const legend = page.getByRole('dialog', { name: 'Legend' })
  expect((await overlay(legend)).radius).toBe('2px')
  await page.keyboard.press('Escape')
  await expect(legend).toHaveCount(0)
  // Command palette
  await page.getByRole('button', { name: /search/i }).click()
  const palette = page.locator('[data-slot="dialog-content"]')
  expect((await overlay(palette)).radius).toBe('2px')
  // Esc belongs to the palette's field once it has focus
  await expect(palette.getByRole('combobox')).toBeFocused()
  await page.keyboard.press('Escape')
  await expect(palette).toHaveCount(0)
  // Edit sheet: its left edge, its fields, and the confirmation it asks before deleting
  await page.getByRole('button', { name: 'edit registry (E)' }).click()
  const sheet = page.getByRole('dialog', { name: 'Edit registry' })
  await overlay(sheet, 'left')
  expect((await frame(sheet.getByLabel('Title', { exact: true }).first())).radius).toBe('2px')
  expect((await frame(sheet.getByRole('combobox', { name: 'Service' }))).radius).toBe('2px')
  await sheet.getByRole('button', { name: 'Delete service' }).click()
  const confirm = page.getByRole('alertdialog')
  expect((await overlay(confirm)).radius).toBe('2px')
  await confirm.getByRole('button', { name: 'Cancel' }).click()
  await page.keyboard.press('Escape')
  await expect(sheet).toHaveCount(0)
})

// Focus is a solid 1 px accent line 1 px outside the control, not shadcn's translucent 3 px ring. A focused field
// shows two accent rings, its border and that outline; they are concentric (author's correction 3): the outline's
// corner radius is the border's 2 px plus the 1 px gap plus the 1 px border, so its corner pixel is cut away
test('focus: a solid 1 px accent outline 1 px out; a focused field\'s two rings are concentric', async ({ page }) => {
  await page.goto('/')
  const accent = await token(page, '--ring')
  expect(accent).toBe('rgb(130, 36, 31)')
  // Keyboard modality first (a key press), then the pencil: what Tab reaches first depends on the page's state
  await page.keyboard.press('Shift')
  await page.getByRole('button', { name: 'edit registry (E)' }).focus()
  const ring = () => page.evaluate(() => {
    const c = getComputedStyle(document.activeElement!)
    return [c.outlineStyle, c.outlineWidth, c.outlineColor, c.outlineOffset, c.boxShadow].join(' | ')
  })
  await expect.poll(ring).toBe(`solid | 1px | ${accent} | 1px | none`)

  await page.getByRole('button', { name: 'edit registry (E)' }).click()
  const sheet = page.getByRole('dialog', { name: 'Edit registry' })
  const title = sheet.getByLabel('Title', { exact: true }).first()
  await title.click()
  // The sheet slides in: measure once it has settled
  await expect.poll(async () => (await sheet.boundingBox())?.x).toBe(0)
  // The field's colours transition: read them once they settle
  const look = () => title.evaluate((e) => {
    const c = getComputedStyle(e)
    return [c.borderTopColor, c.borderTopWidth, c.borderTopLeftRadius, c.outlineStyle, c.outlineWidth, c.outlineColor, c.outlineOffset, c.boxShadow].join(' | ')
  })
  await expect.poll(look).toBe(`${accent} | 1px | 2px | solid | 1px | ${accent} | 1px | none`)
  const box = (await title.boundingBox())!
  const x = Math.round(box.x), y = Math.round(box.y)
  // From 2 px outside the field (the outline's outer edge) to 8 px inside it
  const p = await pixels(page, { x: x - 2, y: y - 2, width: 10, height: 10 })
  // Outline on its straight top edge, then the 1 px gap, then the border
  expect(isAccent(p[0][6]), `outline top ${p[0][6]}`).toBe(true)
  expect(isAccent(p[1][6]), `gap ${p[1][6]}`).toBe(false)
  expect(isAccent(p[2][6]), `border top ${p[2][6]}`).toBe(true)
  // Corners: an outline of the border's own 2 px radius would cover these two pixels; a concentric one (4 px) does not
  expect(isAccent(p[0][1]), `outline corner ${p[0][1]}`).toBe(false)
  expect(isAccent(p[1][0]), `outline corner ${p[1][0]}`).toBe(false)
  await page.keyboard.press('Escape')
})

// The ":" of "host:port" between a row's port and its service, in a cell of its own of a fixed width: at the same x in
// every row, project and outside the registry alike (the user rule on aligned indicators), measured, not assumed
test('":" between port and service stands in its own fixed cell, at one x in every row', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  await expand(page, /system/)
  const colons = page.getByTestId('colon')
  expect(await colons.count()).toBeGreaterThanOrEqual(4)
  const edges = await colons.evaluateAll((els) => els.map((e) => {
    const r = e.getBoundingClientRect()
    return `${Math.round(r.left)}-${Math.round(r.right)}`
  }))
  expect(new Set(edges).size, edges.join(' ')).toBe(1)
  const first = colons.first()
  expect(await first.textContent()).toBe(':')
  expect(await first.getAttribute('aria-hidden')).toBe('true')
  expect(Math.round((await first.boundingBox())!.width)).toBe(6)
  // The service starts after it, the port ends before it
  const row = page.locator('[data-key="demo/tunnel"]')
  const colon = (await row.getByTestId('colon').boundingBox())!
  expect((await row.getByTestId('desc').boundingBox())!.x).toBeGreaterThanOrEqual(colon.x + colon.width)
  const port = (await row.getByText('7723', { exact: true }).boundingBox())!
  expect(port.x + port.width).toBeLessThanOrEqual(colon.x)
})

// ▶ and ■ are filled shapes with straight cuts, as the wordmark's strokes end; the line icons end square too
test('▶/■ are filled shapes; icons end with straight cuts', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const ink = await token(page, '--foreground')
  for (const key of ['demo/web', 'demo/broken']) {
    const mark = page.locator(`[data-key="${key}"]`).getByTestId('toggle').locator('svg [data-fill]')
    await expect(mark).toHaveCount(1)
    expect(await mark.evaluate((e) => [getComputedStyle(e).fill, getComputedStyle(e).stroke].join(' | '))).toBe(`${ink} | none`)
  }
  const pencil = page.getByRole('button', { name: 'edit registry (E)' }).locator('svg')
  expect(await pencil.evaluate((e) => [getComputedStyle(e).strokeLinecap, getComputedStyle(e).strokeLinejoin].join(' '))).toBe('butt miter')
})

// The selected row: the neutral background and two 1 px accent bridges, top and bottom, as the wordmark's O is closed;
// never a pink tint, which next to a red "crashed" dot read as a status. And no accent separators in the list
test('selected row: neutral background and two accent bridges; no accent line anywhere in the list', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const tunnel = page.locator('[data-key="demo/tunnel"]')
  await tunnel.getByText('7723', { exact: true }).click()
  await expect(tunnel).toHaveAttribute('data-selected', 'true')
  const accent = await token(page, '--accent')
  // Tailwind composes its shadow utilities with empty ring layers: only the visible layers count
  const look = () => tunnel.evaluate((e) => [getComputedStyle(e).backgroundColor, getComputedStyle(e).boxShadow.split(/, (?=rgb)/).filter((l) => !l.startsWith('rgba(0, 0, 0, 0)')).join(', ')].join(' | '))
  await expect.poll(look).toBe(`${await token(page, '--secondary')} | ${accent} 0px 1px 0px 0px inset, ${accent} 0px -1px 0px 0px inset`)
  const lines = await page.locator('[data-testid="list"] *').evaluateAll((els, a) => els.filter((e) => {
    const c = getComputedStyle(e)
    return [c.borderTopColor, c.borderBottomColor].some((b, i) => b === a && (i === 0 ? c.borderTopWidth : c.borderBottomWidth) !== '0px')
  }).length, accent)
  expect(lines).toBe(0)
})

// Group headings in mono caps with tracking, as the wordmark; the name keeps its own casing for assistive technology
// and in the tooltip
test('group headings are mono caps with tracking; the accessible name keeps the original casing', async ({ page }) => {
  await page.goto('/')
  const project = page.getByRole('button', { name: /Демо/ })
  await expect(project).toBeVisible()
  await expect(project).not.toHaveAccessibleName(/ДЕМО/)
  const caps = project.getByTestId('caps')
  await expect(caps).toHaveAttribute('title', 'Демо')
  const look = (l: ReturnType<Page['locator']>) => l.evaluate((e) => {
    const c = getComputedStyle(e)
    return [c.textTransform, c.letterSpacing, c.fontFamily.split(',')[0], c.fontSize].join(' | ')
  })
  const mono = 'uppercase | 0.8px | "JetBrains Mono" | 10px'
  expect(await look(caps)).toBe(mono)
  for (const name of [/outside the registry/, /system/]) {
    const header = page.getByTestId('group-header').filter({ hasText: name }).first()
    expect(await look(header.getByTestId('caps'))).toBe(mono)
  }
  // At 320 px the longest heading is not cut: a group without a block port gives that cell to its title, and the
  // counts stay in their column (checked by the group count test)
  const outside = page.getByTitle('outside the registry', { exact: true })
  expect(await outside.evaluate((e) => e.parentElement!.scrollWidth <= e.parentElement!.clientWidth)).toBe(true)
})

// Author's correction 1: an activity's sub-header puts its icon in the rows' status-dot column (indented after the dots
// it read as part of the row above). The icon is the "[:]" of the wordmark, an SVG from assets/brand; the header is a
// button that collapses the activity's rows, the icon turning 90° (transform only, 150 ms, none under reduced motion),
// and ↑↓ skip the collapsed rows. The activity and its one reserved service are written straight into the run's
// registry copy, and the copy's text is put back at the end: nothing is booked or released, so no port is probed.
// Its port is 7727 of the fixture's block: 7722–7725 all hold fixture services or the daemon (a port is booked once
// per registry), and 7726 is CI's listener outside the registry; a reserved service binds nothing
test('activity header: a muted chevron in the dot column, turned as the groups\' chevrons; collapses its rows; ↑↓ skip them', async ({ page }) => {
  const registry = join(process.env.PORTER_E2E_HOME!, 'r.yaml')
  const original = readFileSync(registry, 'utf8')
  // Earlier tests release their activities, which leaves demo without an `activities` key: add one after its services
  expect(original).not.toMatch(/^ {4}activities:/m)
  const lastService = original.split('\n').find((l) => l.includes('id: broken'))!
  writeFileSync(registry, original.replace(lastService, `${lastService}
    activities:
      - { id: e2e-fold, title: fold stand, opened: "2026-12-05", services: [{ port: 7727, id: fold, title: fold row, kind: reserved }] }`))
  try {
    await page.goto('/')
    await expand(page, /Демо/)
    const group = page.getByRole('group', { name: 'activity fold stand' })
    const header = group.getByRole('button', { name: /fold stand/ })
    const row = page.locator('[data-key="demo/fold"]')
    await expect(row).toBeVisible()
    await expect(header).toHaveAttribute('aria-expanded', 'true')
    // The icon: the groups' own chevron (author, 2026-12-05, replacing the wordmark's "[:]"), in the muted colour of
    // the header's text, no text of its own; centred on the rows' status dots
    const icon = header.getByTestId('activity-icon')
    const chevron = icon.getByTestId('chevron')
    await expect(chevron).toHaveClass(/lucide-chevron-right/)
    expect((await icon.textContent())!.trim()).toBe('')
    const muted = await header.getByTestId('activity-title').evaluate((e) => getComputedStyle(e).color)
    expect(await chevron.evaluate((e) => getComputedStyle(e).color)).toBe(muted)
    expect(await chevron.evaluate((e) => getComputedStyle(e).color)).toBe('rgb(108, 110, 107)')
    const centre = (l: ReturnType<Page['locator']>) => l.evaluate((e) => {
      const r = e.getBoundingClientRect()
      return Math.round((r.left + r.right) / 2)
    })
    const dotX = await centre(row.getByTestId('dot'))
    expect(await centre(icon)).toBe(dotX)
    expect(await centre(page.locator('[data-key="demo/web"]').getByTestId('dot'))).toBe(dotX)
    // The title starts at the port column
    const portX = await row.getByText('7727', { exact: true }).evaluate((e) => Math.round(e.getBoundingClientRect().left))
    expect(await header.getByTestId('activity-title').evaluate((e) => Math.round(e.getBoundingClientRect().left))).toBe(portX)
    // The turn: transform only, 150–200 ms; open points down (90°), as an open project's chevron does
    const motion = (l = chevron) => l.evaluate((e) => {
      const c = getComputedStyle(e)
      return { rotate: c.rotate, transform: c.transform, property: c.transitionProperty, duration: parseFloat(c.transitionDuration) * 1000 }
    })
    const open = await motion()
    expect(open.rotate).toBe('90deg')
    // The same chevron and turn in the project's header
    const project = await motion(page.getByRole('button', { name: /Демо/ }).getByTestId('chevron'))
    expect(project).toEqual(open)
    expect(open.property).toMatch(/transform/)
    expect(open.property).not.toMatch(/all|color|width|height/)
    expect(open.duration).toBeGreaterThanOrEqual(150)
    expect(open.duration).toBeLessThanOrEqual(200)

    // Collapse by click: the rows go, the chevron turns back to point right
    await header.click()
    await expect(header).toHaveAttribute('aria-expanded', 'false')
    await expect(row).toHaveCount(0)
    await expect.poll(async () => (await motion()).rotate).toBe('none')
    // ↓ from the project's last row stays there: the collapsed row is skipped
    const broken = page.locator('[data-key="demo/broken"]')
    await broken.getByTestId('dot').click()
    await expect(broken).toHaveAttribute('data-selected', 'true')
    await page.keyboard.press('ArrowDown')
    await expect(broken).toHaveAttribute('data-selected', 'true')
    // From the keyboard: Tab reaches the header, Enter opens it; then ↓ walks into the activity's row
    await header.focus()
    await page.keyboard.press('Enter')
    await expect(header).toHaveAttribute('aria-expanded', 'true')
    await expect(row).toBeVisible()
    await expect.poll(async () => (await motion()).rotate).toBe('90deg')
    await page.keyboard.press('ArrowDown')
    await expect(row).toHaveAttribute('data-selected', 'true')
    // Reduced motion: the state changes, the turn is not animated
    await page.emulateMedia({ reducedMotion: 'reduce' })
    expect((await motion()).property).toBe('none')
    await page.emulateMedia({ reducedMotion: 'no-preference' })
  } finally {
    writeFileSync(registry, original)
  }
  await expect(page.getByRole('group', { name: 'activity fold stand' })).toHaveCount(0)
})

// Author's correction 4: inside overlays a thin accent rule separates sections and sits ABOVE each section title, the
// same in the legend and the edit sheet (the sheet's placement); titles in mono caps. The first section of the legend
// follows the overlay's own border, so there is nothing to separate there
test('overlays: a 1 px accent rule above each section title, the same in the legend and the edit sheet', async ({ page }) => {
  await page.goto('/')
  const accent = await token(page, '--accent')
  const titles = (l: ReturnType<Page['locator']>) => l.locator('[data-section-title]').evaluateAll((els) => els.map((e) => {
    const c = getComputedStyle(e)
    const caps = e.querySelector('[data-testid="caps"]')!
    return {
      rule: `${c.borderTopWidth} ${c.borderTopStyle} ${c.borderTopColor}`,
      padding: c.paddingTop,
      // The rule is the box's top edge; the title's text starts below it
      textBelow: caps.getBoundingClientRect().top - e.getBoundingClientRect().top,
      caps: getComputedStyle(caps).textTransform,
    }
  }))
  const rule = `1px solid ${accent}`
  await page.getByRole('button', { name: 'legend: what the marks and keys mean' }).click()
  const legend = page.getByRole('dialog', { name: 'Legend' })
  await expect(legend).toBeVisible()
  const inLegend = await titles(legend)
  expect(inLegend.length).toBeGreaterThanOrEqual(4)
  expect(inLegend[0].rule.startsWith('0px')).toBe(true)
  for (const t of inLegend.slice(1)) expect(t.rule).toBe(rule)
  await page.keyboard.press('Escape')
  await expect(legend).toHaveCount(0)

  await page.getByRole('button', { name: 'edit registry (E)' }).click()
  const sheet = page.getByRole('dialog', { name: 'Edit registry' })
  await expect(sheet).toBeVisible()
  const inSheet = await titles(sheet)
  expect(inSheet.length).toBe(3)
  for (const t of inSheet) expect(t.rule).toBe(rule)
  // One placement: the same gap between the rule and the title, the text below the rule, caps
  for (const t of [...inLegend.slice(1), ...inSheet]) {
    expect(t.padding).toBe(inSheet[0].padding)
    expect(t.textBelow).toBeGreaterThan(0)
    expect(t.caps).toBe('uppercase')
  }
  await page.keyboard.press('Escape')
})

// Variant B's compact confirmation (author's decision 6): the consequence in a left-aligned title, the facts, and the
// actions in one row, Cancel then Stop, inside the dialog's light border; the edit sheet's confirmations alike
test('stop dialog: compact, title on the left, Cancel and Stop in one row inside the light border', async ({ page }) => {
  await page.goto('/')
  await expand(page, /Демо/)
  const web = page.locator('[data-key="demo/web"]')
  await expect(web.getByTestId('dot')).toHaveAttribute('aria-label', /./)
  const holder = spawn(process.execPath, ['-e', "require('net').createServer((c) => c.destroy()).listen(7722, '127.0.0.1')"], { stdio: 'ignore' })
  const check = async (dialog: ReturnType<Page['locator']>, cancel: string, action: string) => {
    await expect(dialog).toBeVisible()
    // The dialog zooms in for 100 ms: measure once it has settled
    await page.waitForTimeout(200)
    const box = (await dialog.boundingBox())!
    expect(box.width).toBeLessThanOrEqual(300)
    expect(await dialog.getByRole('heading').evaluate((e) => getComputedStyle(e).textAlign)).toMatch(/^(left|start)$/)
    const c = (await dialog.getByRole('button', { name: cancel }).boundingBox())!
    const a = (await dialog.getByRole('button', { name: action }).boundingBox())!
    expect(Math.round(c.y)).toBe(Math.round(a.y))
    expect(c.x + c.width).toBeLessThanOrEqual(a.x)
    for (const b of [c, a]) {
      expect(b.x).toBeGreaterThanOrEqual(box.x)
      expect(b.x + b.width).toBeLessThanOrEqual(box.x + box.width)
      expect(b.y + b.height).toBeLessThanOrEqual(box.y + box.height)
    }
    expect((await frame(dialog)).border).toBe(await token(page, '--border'))
  }
  try {
    await expect.poll(() => web.getByTestId('dot').getAttribute('aria-label'), { timeout: 20000 }).not.toMatch(/^stopped$/)
    await web.getByTestId('toggle').click()
    const dialog = page.getByRole('alertdialog')
    await check(dialog, 'Cancel', 'Stop')
    // The facts: names muted, values in ink
    const fact = dialog.locator('dd').first()
    expect(await fact.evaluate((e) => getComputedStyle(e).color)).toBe(await token(page, '--foreground'))
    expect(await dialog.locator('dt').first().evaluate((e) => getComputedStyle(e).color)).toBe(await token(page, '--muted-foreground'))
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
  } finally {
    holder.kill()
  }
  // The edit sheet's confirmation uses the same footer
  await page.getByRole('button', { name: 'edit registry (E)' }).click()
  const sheet = page.getByRole('dialog', { name: 'Edit registry' })
  await sheet.getByRole('button', { name: 'Delete service' }).click()
  const confirm = page.getByRole('alertdialog')
  await check(confirm, 'Cancel', 'Delete')
  await confirm.getByRole('button', { name: 'Cancel' }).click()
  await page.keyboard.press('Escape')
  await expect(sheet).toHaveCount(0)
})
