import type { Result } from './snapshot.ts'
import { strings } from './strings.ts'

/** Никогда не бросает: интерфейс показывает любой отказ одинаково — через Result. */
async function post(path: string): Promise<Result> {
  try {
    const r = await fetch(path, { method: 'POST', headers: { 'X-Porter': '1' } })
    const body = (await r.json().catch(() => undefined)) as Partial<Result> | undefined
    if (!r.ok) return { ok: false, error: body?.error ?? `HTTP ${r.status}`, detail: body?.detail }
    if (!body || typeof body.ok !== 'boolean') return { ok: false, error: strings.errors.notJson }
    return body as Result
  } catch (e) {
    return { ok: false, error: e instanceof Error ? e.message : String(e) }
  }
}

/** The panel's registry edits (spec §7.8): only these operations and parameters; the API rejects anything else. */
export interface EditParams {
  service: { key: string; title?: string; port?: number }
  'delete-service': { key: string }
  'delete-project': { project: string }
  activity: { project: string; id: string; title: string }
  release: { project: string; activity: string }
}

/** `POST /api/edit/<op>` takes its parameters in the query, with no body; a parameter left undefined is not sent. */
export function editPath<K extends keyof EditParams>(op: K, params: EditParams[K]): string {
  const q = new URLSearchParams()
  for (const [name, value] of Object.entries(params)) if (value !== undefined) q.set(name, String(value))
  return `/api/edit/${op}?${q}`
}

export const api = {
  start: (key: string) => post(`/api/start?key=${encodeURIComponent(key)}`),
  stop: (key: string) => post(`/api/stop?key=${encodeURIComponent(key)}`),
  stopForeign: (t: { pid: number } | { container: string }) =>
    post('container' in t ? `/api/stop-foreign?container=${encodeURIComponent(t.container)}` : `/api/stop-foreign?pid=${t.pid}`),
  edit: <K extends keyof EditParams>(op: K, params: EditParams[K]) => post(editPath(op, params)),
}
