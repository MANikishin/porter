// The header's tooltips (author, 2026-12-05): a title and two to four lines each, built only from the snapshot.
// DOM-free: the root unit tests read it (tests/web/header.test.ts)
import { isRunning } from './activity.ts'
import type { ServiceView, Snapshot, Status } from './snapshot.ts'
import { strings } from './strings.ts'

/** A tooltip: a title, then lines; `mono` for paths, keys and error lines, which are read exactly. */
export interface Tip {
  title: string
  lines: { text: string; mono?: boolean }[]
}

const t = strings.header
// How many of a list a tooltip names before "+N more"
const SHOWN = 3

function capped<T>(items: readonly T[], line: (item: T) => string): Tip['lines'] {
  const lines = items.slice(0, SHOWN).map((i) => ({ text: line(i), mono: true }))
  return items.length > SHOWN ? [...lines, { text: t.registry.more(items.length - SHOWN) }] : lines
}

export function registryTip(snap: Snapshot): Tip {
  const projects = new Set(snap.services.map((s) => s.project)).size
  const lines: Tip['lines'] = [{ text: snap.registry.file, mono: true }, { text: t.registry.counts(projects, snap.services.length) }]
  if (snap.registry.ok) return { title: t.registry.valid, lines }
  return {
    title: t.registry.invalid,
    lines: [...lines, ...capped(snap.registry.errors, (e) => t.registry.error(e.line, e.message)), { text: t.registry.keeps }],
  }
}

export function dockerTip(snap: Snapshot): Tip {
  if (!snap.dockerOk) return { title: t.docker.unreachable, lines: [{ text: t.docker.notManaged }, { text: t.docker.start }] }
  const docker = snap.services.filter((s) => s.kind === 'docker')
  const outside = [...snap.foreign, ...snap.system].filter((f) => f.container).length
  const lines: Tip['lines'] = [{ text: docker.length ? t.docker.inRegistry(docker.length, docker.filter((s) => isRunning(s.status)).length) : t.docker.noneInRegistry }]
  if (outside) lines.push({ text: t.docker.outside(outside) })
  return { title: t.docker.reachable, lines }
}

// The order of the split: what runs, what needs attention, what stands. "running" holds running-foreign too, since
// the header counts both (lib/activity.ts); the line says how many of them were started outside porter
const SPLIT: Status[] = ['running', 'starting', 'unhealthy', 'crashed', 'conflict', 'docker-down', 'stopped']

/** "3/6": running is what lib/activity.ts counts (running, starting, not responding, started outside porter) over every
 * service of the registry, bookings included; the lines split the total by status and say how bookings count. */
export function runningTip(services: readonly ServiceView[]): Tip {
  const n = (status: Status) => services.filter((s) => s.status === status).length
  const lines: Tip['lines'] = []
  for (const status of SPLIT) {
    const count = status === 'running' ? n('running') + n('running-foreign') : n(status)
    if (!count) continue
    const foreign = status === 'running' ? n('running-foreign') : 0
    lines.push({ text: foreign ? t.running.outside(count, foreign) : t.running.count(strings.status[status], count) })
  }
  const bookings = services.filter((s) => s.kind === 'reserved').length
  if (bookings) lines.push({ text: t.running.bookings(bookings, services.length) })
  return { title: t.running.title(services.filter((s) => isRunning(s.status)).length, services.length), lines }
}

export function crashedTip(snap: Snapshot): Tip {
  return { title: t.crashed(snap.crashed), lines: capped(snap.services.filter((s) => s.status === 'crashed'), (s) => s.key) }
}
