// The snapshot of the daemon (crates/porter/src/daemon/snapshot.rs): the fields of v0.1, which keep their names,
// and the fields v2 adds. The panel reads it through these types only. The Status union below is also read by the
// Rust test `every_status_serialises_as_a_v01_status` (crates/porter/tests/reconcile.rs): keep it on one line.

export type Status = 'stopped' | 'starting' | 'running' | 'running-foreign' | 'unhealthy' | 'crashed' | 'conflict' | 'docker-down'

/** How a service runs: a process the daemon starts, a container, or a port only booked. */
export type Kind = 'process' | 'docker' | 'reserved'

/** One problem of the registry file, as `porter check` reports it. */
export interface Issue {
  level: 'error' | 'warning'
  code: string
  message: string
  path: (string | number)[]
  line?: number
}

export interface ServiceView {
  key: string
  project: string
  projectTitle: string
  service: string
  title: string
  port: number
  kind: Kind
  status: Status
  pid?: number
  holder?: string
  container?: string
  problem?: string
  canStart: boolean
  canStop: boolean
  stopNeedsConfirm: boolean
  /** The open activity the service belongs to. */
  activity?: string
  /** Percent of one core over the process tree or the container, while the panel is connected. */
  cpu?: number
  /** Bytes over the process tree or the container. */
  rss?: number
}

export interface ForeignView {
  port: number
  ports: number[]
  pid?: number
  pgid?: number
  container?: string
  command: string
  cwd?: string
  guess?: string
  avoid?: string
  canStop: boolean
  cpu?: number
  rss?: number
}

export interface ActivityView {
  project: string
  id: string
  title: string
  /** `YYYY-MM-DD`, the day it was opened. */
  opened: string
  services: string[]
}

export interface ProjectView {
  id: string
  /** First port of each block the project owns. */
  blocks: number[]
  cpu?: number
  rss?: number
}

export interface Snapshot {
  at: number
  registry: { ok: boolean; file: string; errors: Issue[] }
  dockerOk: boolean
  services: ServiceView[]
  foreign: ForeignView[]
  system: ForeignView[]
  crashed: number
  activities: ActivityView[]
  projects: ProjectView[]
  /** Ports in a block (`allocation.block_size`). */
  blockSize: number
}

/** The answer of an action (start, stop, an edit). */
export interface Result { ok: boolean; error?: string; detail?: string }

/** A snapshot as it arrives. The daemon always sends the v2 fields; a v0.1 snapshot (tests/e2e) has none of them. */
export type RawSnapshot = Omit<Snapshot, 'activities' | 'projects' | 'blockSize'> & Partial<Pick<Snapshot, 'activities' | 'projects' | 'blockSize'>>

/** The one place the v2 fields get their defaults; past it they are always there. No blocks — no port strip. */
export function normalize(raw: RawSnapshot): Snapshot {
  return { ...raw, activities: raw.activities ?? [], projects: raw.projects ?? [], blockSize: raw.blockSize ?? 0 }
}
