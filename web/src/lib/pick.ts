// DOM-free: the root unit tests check it (tests/web/pick.test.ts).

/** The item `match` finds, else the first: a choice that disappeared (a deleted project) falls back to one that exists. */
export const pickOr = <T>(items: readonly T[], match: (item: T) => boolean): T | undefined => items.find(match) ?? items[0]
