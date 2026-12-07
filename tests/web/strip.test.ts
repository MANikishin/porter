import { describe, expect, it } from 'vitest'
import { stripRanges } from '../../web/src/lib/strip.ts'

// The port strip shows the user's own blocks (spec §8, POR-8), not v0.1's fixed 7600–7729
describe('stripRanges', () => {
  it('one block is one range of block_size ports', () => {
    expect(stripRanges([{ blocks: [7600] }], 10)).toEqual([{ from: 7600, to: 7609 }])
  })

  it('blocks of all projects, sorted; adjacent blocks merge into one range', () => {
    expect(stripRanges([{ blocks: [7620] }, { blocks: [7600, 7610] }, { blocks: [7720] }], 10)).toEqual([
      { from: 7600, to: 7629 },
      { from: 7720, to: 7729 },
    ])
  })

  it('a block listed twice or overlapping counts once', () => {
    expect(stripRanges([{ blocks: [7600] }, { blocks: [7600, 7605] }], 10)).toEqual([{ from: 7600, to: 7614 }])
  })

  it('no blocks, no strip; a block never runs past 65535', () => {
    expect(stripRanges([], 10)).toEqual([])
    expect(stripRanges([{ blocks: [] }], 10)).toEqual([])
    expect(stripRanges([{ blocks: [65530] }], 10)).toEqual([{ from: 65530, to: 65535 }])
  })
})
