import { describe, expect, it } from 'vitest'
import { crashedTip, dockerTip, registryTip, runningTip, type Tip } from '../../web/src/lib/header.ts'
import type { ForeignView, ServiceView, Snapshot, Status } from '../../web/src/lib/snapshot.ts'

// The header's tooltips (author, 2026-12-05): a title and a few lines, built only from what the snapshot carries.
// Made-up data throughout
const svc = (key: string, status: Status, kind: ServiceView['kind'] = 'process'): ServiceView => ({
  key, project: key.split('/')[0], projectTitle: key, service: key.split('/')[1], title: key, port: 7601, kind, status,
  canStart: false, canStop: false, stopNeedsConfirm: false,
})
const foreign = (over: Partial<ForeignView> = {}): ForeignView => ({ port: 7650, ports: [7650], command: 'x', canStop: false, ...over })
const snap = (over: Partial<Snapshot> = {}): Snapshot => ({
  at: 1, registry: { ok: true, file: '/tmp/made-up/registry.yaml', errors: [] }, dockerOk: true,
  services: [], foreign: [], system: [], crashed: 0, activities: [], projects: [], blockSize: 10, ...over,
})
const issue = (message: string, line?: number) => ({ level: 'error' as const, code: 'made-up', path: [], message, line })
const text = (t: Tip) => [t.title, ...t.lines.map((l) => l.text)]

describe('registry tooltip', () => {
  it('valid: the file, then projects and services', () => {
    const t = registryTip(snap({ services: [svc('a/web', 'running'), svc('a/db', 'stopped'), svc('b/api', 'stopped')] }))
    expect(text(t)).toEqual(['Registry valid', '/tmp/made-up/registry.yaml', '2 projects · 3 services'])
    expect(t.lines[0].mono).toBe(true)
  })
  it('one project and one service in the singular', () => {
    expect(text(registryTip(snap({ services: [svc('a/web', 'running')] })))[2]).toBe('1 project · 1 service')
  })
  it('errors: at most three "line N: message", then "+N more", and that the daemon keeps the last valid version', () => {
    const errors = [1, 2, 3, 4, 5].map((n) => issue(`bad ${n}`, n * 10))
    const t = registryTip(snap({ registry: { ok: false, file: '/tmp/made-up/registry.yaml', errors } }))
    expect(text(t)).toEqual([
      'Registry has errors', '/tmp/made-up/registry.yaml', '0 projects · 0 services',
      'line 10: bad 1', 'line 20: bad 2', 'line 30: bad 3', '+2 more', 'the daemon keeps the last valid version',
    ])
    expect(t.lines.filter((l) => l.mono).map((l) => l.text)).toEqual(['/tmp/made-up/registry.yaml', 'line 10: bad 1', 'line 20: bad 2', 'line 30: bad 3'])
  })
  it('an error without a line says so', () => {
    const t = registryTip(snap({ registry: { ok: false, file: 'r.yaml', errors: [issue('not YAML')] } }))
    expect(text(t)).toContain('not YAML')
    expect(text(t)).not.toContain('+0 more')
  })
})

describe('docker tooltip', () => {
  it('reachable: container services of the registry, running ones, and containers outside it', () => {
    const t = dockerTip(snap({
      services: [svc('a/db', 'running', 'docker'), svc('a/q', 'stopped', 'docker'), svc('a/web', 'running')],
      foreign: [foreign({ container: 'cache' }), foreign()],
      system: [foreign({ container: 'proxy' })],
    }))
    expect(text(t)).toEqual(['Docker reachable', '2 container services in the registry, 1 running', '2 containers outside the registry'])
  })
  it('reachable with nothing to show', () => {
    expect(text(dockerTip(snap()))).toEqual(['Docker reachable', 'no container services in the registry'])
  })
  it('unreachable: what that means and what to do', () => {
    expect(text(dockerTip(snap({ dockerOk: false })))).toEqual([
      'Docker unreachable', 'container services are not managed', 'start Docker Desktop or the Docker engine',
    ])
  })
})

describe('running count tooltip', () => {
  it('says what is counted, splits the total by status and names the bookings', () => {
    const t = runningTip([
      svc('a/web', 'running'), svc('a/api', 'running-foreign'), svc('a/w', 'starting'), svc('a/h', 'unhealthy'),
      svc('a/x', 'crashed'), svc('a/y', 'conflict'), svc('a/db', 'docker-down', 'docker'), svc('a/z', 'stopped'),
      svc('a/port-7605', 'stopped', 'reserved'), svc('a/hook', 'running-foreign', 'reserved'),
    ])
    expect(text(t)).toEqual([
      '5 of 10 registry services running',
      'running: 3, of them 2 started outside porter',
      'starting: 1',
      'not responding: 1',
      'crashed: 1',
      'port held by another process: 1',
      'docker unavailable: 1',
      'stopped: 2',
      'bookings without a command: 2 of the 10, running while something answers on their port',
    ])
  })
  it('only the statuses there are', () => {
    expect(text(runningTip([svc('a/web', 'running'), svc('a/db', 'stopped')]))).toEqual(['1 of 2 registry services running', 'running: 1', 'stopped: 1'])
  })
})

describe('crashed tooltip', () => {
  it('the count and up to three names, then "+N more"', () => {
    const s = ['a/one', 'a/two', 'b/three', 'b/four'].map((k) => svc(k, 'crashed'))
    const t = crashedTip(snap({ crashed: 4, services: [...s, svc('a/ok', 'running')] }))
    expect(text(t)).toEqual(['4 services crashed', 'a/one', 'a/two', 'b/three', '+1 more'])
    expect(t.lines.slice(0, 3).every((l) => l.mono)).toBe(true)
  })
  it('one service in the singular', () => {
    expect(crashedTip(snap({ crashed: 1, services: [svc('a/one', 'crashed')] })).title).toBe('1 service crashed')
  })
})
