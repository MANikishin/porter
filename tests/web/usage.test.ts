import { describe, expect, it } from 'vitest'
import { formatCpu, formatRam } from '../../web/src/lib/usage.ts'

// The metric cells have a fixed width (the rule on aligned indicators): every value fits its widest form,
// "1600%" for CPU (percent of one core: 16 busy cores) and four characters for RAM
describe('formatCpu', () => {
  it('nothing collected is an empty cell', () => expect(formatCpu(undefined)).toBe(''))
  it('one decimal under 10 %, whole numbers above', () => {
    expect(formatCpu(0)).toBe('0%')
    expect(formatCpu(0.04)).toBe('0%')
    expect(formatCpu(3.24)).toBe('3.2%')
    expect(formatCpu(9.96)).toBe('10%')
    expect(formatCpu(12.6)).toBe('13%')
    expect(formatCpu(1600)).toBe('1600%')
  })
  it('never wider than 5 characters', () => {
    for (const v of [0, 0.05, 9.94, 9.95, 99.5, 999.4, 1599.6, 9999]) expect(formatCpu(v).length).toBeLessThanOrEqual(5)
  })
})

describe('formatRam', () => {
  const MB = 1024 * 1024
  it('nothing collected is an empty cell', () => expect(formatRam(undefined)).toBe(''))
  it('megabytes up to 999M, then gigabytes with one decimal under 10G', () => {
    expect(formatRam(0)).toBe('0M')
    expect(formatRam(300 * 1024)).toBe('<1M')
    expect(formatRam(187 * MB)).toBe('187M')
    expect(formatRam(999.4 * MB)).toBe('999M')
    expect(formatRam(999.6 * MB)).toBe('1.0G')
    expect(formatRam(1.25 * 1024 * MB)).toBe('1.3G')
    expect(formatRam(64 * 1024 * MB)).toBe('64G')
  })
  it('never wider than 4 characters', () => {
    for (const v of [0, 1, MB - 1, 999.5 * MB, 9.96 * 1024 * MB, 999 * 1024 * MB, 2 ** 52]) expect(formatRam(v).length).toBeLessThanOrEqual(4)
  })
})
