import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'

const schema = JSON.parse(readFileSync(new URL('../schema/port-registry.v1.json', import.meta.url), 'utf8'))

describe('schema/port-registry.v1.json', () => {
  it('объявляет публичный адрес и draft-07', () => {
    expect(schema.$id).toBe('https://masters.startend.ru/schemas/port-registry.v1.json')
    expect(schema.$schema).toBe('http://json-schema.org/draft-07/schema#')
  })
  it('фиксирует версию 1', () => {
    expect(schema.properties.version).toEqual({ const: 1 })
  })
  it('не использует format и union-типы (ajv-cli strict)', () => {
    const text = JSON.stringify(schema)
    expect(text).not.toMatch(/"format"/)
    expect(text).not.toMatch(/"type":\[/)
  })
})
