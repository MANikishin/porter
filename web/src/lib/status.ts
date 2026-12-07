import type { ServiceView, Status } from './snapshot.ts'
import { strings } from './strings.ts'

export const STATUS: Record<Status, { label: string; dot: string }> = {
  running: { label: strings.status.running, dot: 'bg-status-ok' },
  starting: { label: strings.status.starting, dot: 'bg-status-ok/40 animate-pulse' },
  unhealthy: { label: strings.status.unhealthy, dot: 'bg-status-foreign' },
  'running-foreign': { label: strings.status['running-foreign'], dot: 'ring-2 ring-inset ring-status-foreign' },
  conflict: { label: strings.status.conflict, dot: 'bg-status-error rounded-[1px]' },
  crashed: { label: strings.status.crashed, dot: 'bg-status-error' },
  stopped: { label: strings.status.stopped, dot: 'ring-1 ring-inset ring-border' },
  'docker-down': { label: strings.status['docker-down'], dot: 'ring-1 ring-inset ring-status-error' },
}

// Who started a live service (spec §8, "started by Porter / from outside"). The daemon holds the process of
// running, starting and unhealthy process services; running-foreign is a service whose port answers without it.
// A container is started by whoever ran it, so a docker service has no origin
const BY_PORTER: readonly Status[] = ['running', 'starting', 'unhealthy']

export function origin(s: Pick<ServiceView, 'status' | 'kind'>): 'porter' | 'outside' | undefined {
  if (s.status === 'running-foreign') return 'outside'
  if (s.kind === 'process' && BY_PORTER.includes(s.status)) return 'porter'
  return undefined
}

/** The status in words, with who started the service when that is known: "running · started by porter". */
export function statusLabel(s: Pick<ServiceView, 'status' | 'kind'>): string {
  const o = origin(s)
  return o ? `${STATUS[s.status].label} · ${strings.origin[o]}` : STATUS[s.status].label
}
