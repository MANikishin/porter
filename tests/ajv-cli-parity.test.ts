import { execFileSync } from 'node:child_process'
import { mkdtempSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { CASES, VALID } from './fixtures.ts'

const AJV = new URL('../node_modules/.bin/ajv', import.meta.url).pathname
const SCHEMA = new URL('../schema/port-registry.v1.json', import.meta.url).pathname
const dir = mkdtempSync(join(tmpdir(), 'porter-ajv-'))

function ajvValid(name: string, text: string): boolean {
  const file = join(dir, `${name.replace(/\W+/g, '-')}.yaml`)
  writeFileSync(file, text)
  try {
    execFileSync(AJV, ['validate', '-s', SCHEMA, '-d', file], { stdio: 'pipe' })
    return true
  } catch {
    return false
  }
}

describe('ajv-cli (как у ученика)', () => {
  it('компилирует схему и принимает VALID — включая порт числом в cmd', () => {
    expect(ajvValid('valid', VALID)).toBe(true)
  })
  for (const c of CASES) {
    it(`${c.structural ? 'ловит' : 'не видит (смысловое правило)'}: ${c.name}`, () => {
      expect(ajvValid(c.name, c.text)).toBe(!c.structural)
    })
  }
})

// v2: the Rust parser and ajv-cli must agree on every fixture of
// crates/porter/tests/fixtures/registry/. Each file's first line says what it
// expects; only `# expect: schema` files are structurally invalid, the rest
// are valid for the schema (their problems, if any, are meaning rules).
const SCHEMA_V2 = new URL('../schema/porter-registry.v2.json', import.meta.url).pathname
const FIXTURES_V2 = new URL('../crates/porter/tests/fixtures/registry/', import.meta.url).pathname

function ajvValidV2(file: string): boolean {
  try {
    execFileSync(AJV, ['validate', '-s', SCHEMA_V2, '-d', file], { stdio: 'pipe' })
    return true
  } catch {
    return false
  }
}

describe('ajv-cli on the v2 schema', () => {
  const files = readdirSync(FIXTURES_V2).filter((f) => f.endsWith('.yaml')).sort()
  it('has the shared fixtures', () => {
    expect(files.length).toBeGreaterThanOrEqual(15)
  })
  for (const f of files) {
    const expectLine = readFileSync(join(FIXTURES_V2, f), 'utf8').split('\n')[0]
    const structural = expectLine === '# expect: schema'
    it(`${structural ? 'rejects' : 'accepts'} ${f} (${expectLine.replace('# expect: ', '')})`, () => {
      expect(expectLine.startsWith('# expect: ')).toBe(true)
      expect(ajvValidV2(join(FIXTURES_V2, f))).toBe(!structural)
    })
  }
})
