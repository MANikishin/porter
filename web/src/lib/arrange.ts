// DOM-free: the root unit tests check it (tests/web/arrange.test.ts).
// Activities are sub-groups inside their project (spec §8): the project's own services first, then each open
// activity, in the registry's order, with its services. The keyboard walks rows in this same order.
import type { ActivityView } from './snapshot.ts'

export interface Arranged<R> {
  plain: R[]
  activities: { activity: ActivityView; rows: R[] }[]
}

/** `activities` are the project's; an activity without rows is kept only when `showEmpty`. */
export function arrange<R extends { activity?: string }>(rows: readonly R[], activities: readonly ActivityView[], showEmpty: boolean): Arranged<R> {
  const known = new Set(activities.map((a) => a.id))
  return {
    plain: rows.filter((r) => r.activity === undefined || !known.has(r.activity)),
    activities: activities
      .map((activity) => ({ activity, rows: rows.filter((r) => r.activity === activity.id) }))
      .filter((g) => showEmpty || g.rows.length > 0),
  }
}

/** The rows in the order they are drawn. */
export const inOrder = <R>(a: Arranged<R>): R[] => [...a.plain, ...a.activities.flatMap((g) => g.rows)]
