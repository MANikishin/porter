import { describe, expect, it } from 'vitest'
import { editPath } from '../../web/src/lib/api.ts'

// The panel's registry edits (spec §7.8): POST /api/edit/<op> with the parameters in the query and no body.
// Only the five operations the daemon knows, and never a command, folder or environment
describe('editPath', () => {
  it('encodes every parameter into the query', () => {
    expect(editPath('service', { key: 'demo/web', title: 'a & b', port: 7722 })).toBe('/api/edit/service?key=demo%2Fweb&title=a+%26+b&port=7722')
    expect(editPath('release', { project: 'demo', activity: 'fix-login' })).toBe('/api/edit/release?project=demo&activity=fix-login')
  })
  it('leaves out parameters that are not given', () => {
    expect(editPath('service', { key: 'demo/web', title: undefined, port: 7723 })).toBe('/api/edit/service?key=demo%2Fweb&port=7723')
  })
})
