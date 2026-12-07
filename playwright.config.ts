import { readFileSync, writeFileSync, mkdtempSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { defineConfig } from '@playwright/test'

const FX = fileURLToPath(new URL('./tests/fixtures/', import.meta.url))
// Конфиг читают и раннер, и каждый воркер: временную папку создаёт только первый, остальные наследуют её через env
const home = (process.env.PORTER_E2E_HOME ??= mkdtempSync(join(tmpdir(), 'porter-e2e-')))
const registry = join(home, 'r.yaml')
writeFileSync(registry, readFileSync(`${FX}e2e-registry.v2.yaml`, 'utf8').replace('{{FX}}', JSON.stringify(FX).slice(1, -1)))

export default defineConfig({
  testDir: 'tests/e2e',
  use: { baseURL: 'http://127.0.0.1:7725', viewport: { width: 320, height: 800 } },
  // The rhythm spec also runs in WebKit and at a device pixel ratio of 2: a half pixel of layout is drawn differently by
  // each engine and ratio (2026-12-05: an 18 px button in a 19 px band, 0.5 px each side by layout, was drawn 1 px
  // above and 0 below by Chromium at both ratios). The other specs run in Chromium at ratio 1 only. The extra projects
  // run on macOS, the author's platform; on Linux texts measured by `cap-line` stand up to 1 px off in them (Chromium
  // at ratio 2: the header's counts; WebKit: the rows' port, 2026-12-05), an open question of panel.md, so there they
  // run only with PORTER_E2E_ENGINES=all
  projects: [
    { name: 'chromium', use: { browserName: 'chromium' } },
    ...(process.platform === 'darwin' || process.env.PORTER_E2E_ENGINES === 'all'
      ? [
          { name: 'chromium-2x', testMatch: /rhythm\.spec/, use: { browserName: 'chromium' as const, deviceScaleFactor: 2 } },
          { name: 'webkit', testMatch: /rhythm\.spec/, use: { browserName: 'webkit' as const } },
          { name: 'webkit-2x', testMatch: /rhythm\.spec/, use: { browserName: 'webkit' as const, deviceScaleFactor: 2 } },
        ]
      : []),
  ],
  webServer: {
    command: 'npm --prefix web run build && cargo run -q --locked -p porter -- daemon run',
    url: 'http://127.0.0.1:7725/api/snapshot',
    env: { PORTER_PORT: '7725', PORTER_REGISTRY: registry, PORTER_HOME: home },
    reuseExistingServer: false,
    timeout: 120000,
  },
})
