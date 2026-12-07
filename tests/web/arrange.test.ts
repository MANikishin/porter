import { describe, expect, it } from 'vitest'
import { arrange, inOrder } from '../../web/src/lib/arrange.ts'

const act = (id: string) => ({ project: 'shop', id, title: `${id} stand`, opened: '2026-12-02', services: [] })
const row = (key: string, activity?: string) => ({ key, activity })

// Activities are sub-groups of their project (spec §8): the project's own services first, then each open activity
// with its services, in the registry's order. ↑↓ walk the rows in the order they are drawn
describe('arrange', () => {
  it('own services first, then each activity with its rows', () => {
    const a = arrange([row('shop/preview', 'fix'), row('shop/web'), row('shop/db'), row('shop/b2', 'b')], [act('fix'), act('b')], true)
    expect(a.plain.map((r) => r.key)).toEqual(['shop/web', 'shop/db'])
    expect(a.activities.map((g) => [g.activity.id, g.rows.map((r) => r.key)])).toEqual([
      ['fix', ['shop/preview']],
      ['b', ['shop/b2']],
    ])
    expect(inOrder(a).map((r) => r.key)).toEqual(['shop/web', 'shop/db', 'shop/preview', 'shop/b2'])
  })

  it('an activity without rows shows only when empty ones are wanted (not under "only active")', () => {
    expect(arrange([row('shop/web')], [act('fix')], true).activities).toHaveLength(1)
    expect(arrange([row('shop/web')], [act('fix')], false).activities).toHaveLength(0)
  })

  it('a row naming an activity the snapshot does not list stays with the project', () => {
    expect(arrange([row('shop/x', 'gone')], [], true).plain.map((r) => r.key)).toEqual(['shop/x'])
  })
})
