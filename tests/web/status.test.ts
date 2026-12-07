import { describe, expect, it } from 'vitest'
import { origin, statusLabel } from '../../web/src/lib/status.ts'

// "Started by porter / from outside" (spec §8): v0.1 told them apart only by the dot (running vs running-foreign);
// the label now says it. Docker containers are started by whoever ran them, so they get no origin
describe('origin and status label', () => {
  it('a live process service the daemon holds was started by porter', () => {
    for (const status of ['running', 'starting', 'unhealthy'] as const) expect(origin({ status, kind: 'process' })).toBe('porter')
    expect(statusLabel({ status: 'running', kind: 'process' })).toBe('running · started by porter')
  })
  it('a service running without the daemon was started from outside', () => {
    expect(origin({ status: 'running-foreign', kind: 'process' })).toBe('outside')
    expect(origin({ status: 'running-foreign', kind: 'reserved' })).toBe('outside')
    expect(statusLabel({ status: 'running-foreign', kind: 'process' })).toBe('running · started outside porter')
  })
  it('stopped, crashed, conflict and docker rows have no origin', () => {
    expect(origin({ status: 'stopped', kind: 'process' })).toBeUndefined()
    expect(origin({ status: 'crashed', kind: 'process' })).toBeUndefined()
    expect(origin({ status: 'conflict', kind: 'process' })).toBeUndefined()
    expect(origin({ status: 'running', kind: 'docker' })).toBeUndefined()
    expect(statusLabel({ status: 'running', kind: 'docker' })).toBe('running')
    expect(statusLabel({ status: 'crashed', kind: 'process' })).toBe('crashed')
  })
})
