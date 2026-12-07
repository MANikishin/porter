// Модуль без DOM: его проверяют модульные тесты корня (tests/web/prune.test.ts).
// Состояние интерфейса по ключам (развёрнутые описания, раскрытые группы) чистится от исчезнувших служб и проектов.
// Нечего убирать — возвращается тот же объект: setState с ним не перерисовывает

export function pruneSet<T>(set: ReadonlySet<T>, alive: ReadonlySet<T>): ReadonlySet<T> {
  if ([...set].every((k) => alive.has(k))) return set
  return new Set([...set].filter((k) => alive.has(k)))
}

export function pruneRecord<V>(rec: Readonly<Record<string, V>>, alive: ReadonlySet<string>): Readonly<Record<string, V>> {
  if (Object.keys(rec).every((k) => alive.has(k))) return rec
  return Object.fromEntries(Object.entries(rec).filter(([k]) => alive.has(k)))
}
