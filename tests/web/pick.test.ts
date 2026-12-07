import { describe, expect, it } from 'vitest'
import { pickOr } from '../../web/src/lib/pick.ts'

// The edit sheet shows the chosen project and service while they exist; once one is gone (deleted from the sheet,
// or from the file) it falls back to the first that exists, never to a project or service that is not there
describe('pickOr', () => {
  const projects = [{ id: 'blog' }, { id: 'shop' }]
  it('the chosen item while it exists', () => expect(pickOr(projects, (p) => p.id === 'shop')).toEqual({ id: 'shop' }))
  it('the first item once the chosen one is gone', () => expect(pickOr(projects, (p) => p.id === 'deleted')).toEqual({ id: 'blog' }))
  it('nothing when there is nothing', () => expect(pickOr([], () => true)).toBeUndefined())
})
