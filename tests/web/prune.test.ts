import { describe, expect, it } from 'vitest'
import { pruneRecord, pruneSet } from '../../web/src/lib/prune.ts'

// Состояние интерфейса по ключам (развёрнутые описания, раскрытые группы) не копит ключи исчезнувших служб и проектов
describe('prune', () => {
  it('pruneSet убирает ключи, которых больше нет', () => {
    expect([...pruneSet(new Set(['a', 'b', 'c']), new Set(['a', 'c', 'd']))]).toEqual(['a', 'c'])
  })
  it('pruneSet без изменений возвращает тот же набор — React не перерисовывает', () => {
    const s = new Set(['a'])
    expect(pruneSet(s, new Set(['a', 'b']))).toBe(s)
  })
  it('pruneRecord убирает ключи, которых больше нет, значения сохраняет', () => {
    expect(pruneRecord({ a: true, b: false, c: false }, new Set(['b', 'c']))).toEqual({ b: false, c: false })
  })
  it('pruneRecord без изменений возвращает тот же объект', () => {
    const r = { a: true }
    expect(pruneRecord(r, new Set(['a']))).toBe(r)
  })
})
