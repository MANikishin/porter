import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const SRC = fileURLToPath(new URL('../../web/src/', import.meta.url))
const CYRILLIC = /[Ѐ-ӿ]/

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name)
    return statSync(path).isDirectory() ? files(path) : /\.(ts|tsx)$/.test(name) ? [path] : []
  })
}

// Comments are not what the user sees: block comments, JSX comments and `//` comments (not `://` of a URL) are dropped
function code(text: string) {
  return text
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .split('\n')
    .map((line) => line.replace(/(^|[^:'"`])\/\/.*$/, '$1'))
    .join('\n')
}

describe('panel strings (spec §8: English, one module)', () => {
  it('no Cyrillic outside comments anywhere in web/src', () => {
    const offenders = files(SRC).flatMap((f) =>
      code(readFileSync(f, 'utf8'))
        .split('\n')
        .map((line, i) => [f.slice(SRC.length), i + 1, line.trim()] as const)
        .filter(([, , line]) => CYRILLIC.test(line)),
    )
    expect(offenders).toEqual([])
  })

  it('the strings live in web/src/lib/strings.ts', async () => {
    const { strings } = await import('../../web/src/lib/strings.ts')
    expect(strings.status.running).toBe('running')
    expect(strings.foreign.outside).toBe('outside the registry')
  })
})
