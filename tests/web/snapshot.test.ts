import { describe, expect, it } from 'vitest'
import { normalize } from '../../web/src/lib/snapshot.ts'

const v01 = { at: 1, registry: { ok: true, file: 'r.yaml', errors: [] }, dockerOk: true, services: [], foreign: [], system: [], crashed: 0 }

// A snapshot of v0.1's shape has no v2 fields (the Node daemon that sent it was removed in T19): the panel must still draw
describe('normalize', () => {
  it('a v0.1 snapshot gets empty v2 fields: no activities, no projects, no strip', () => {
    const s = normalize(v01)
    expect(s.activities).toEqual([])
    expect(s.projects).toEqual([])
    expect(s.blockSize).toBe(0)
    expect(s.services).toBe(v01.services)
  })
  it('a v2 snapshot passes as it is', () => {
    const v2 = { ...v01, activities: [{ project: 'p', id: 'a', title: 'A', opened: '2026-12-04', services: [] }], projects: [{ id: 'p', blocks: [7600] }], blockSize: 10 }
    expect(normalize(v2)).toEqual(v2)
  })
})
