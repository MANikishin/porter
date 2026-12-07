import { describe, expect, it } from 'vitest'
import type { Kind, Status } from '../../web/src/lib/snapshot.ts'
import { countRunning, foreignKey, isActive, isRunning, portUrl } from '../../web/src/lib/activity.ts'

// Все восемь статусов демона: таблица ниже — решение контроллера (журнал спеки, «Фильтр „только активные“»)
const TABLE: [Status, { running: boolean; active: boolean }][] = [
  ['running', { running: true, active: true }],
  ['starting', { running: true, active: true }],
  ['unhealthy', { running: true, active: true }],
  ['running-foreign', { running: true, active: true }],
  ['conflict', { running: false, active: true }],
  ['crashed', { running: false, active: true }],
  ['stopped', { running: false, active: false }],
  ['docker-down', { running: false, active: false }],
]

describe('activity', () => {
  it.each(TABLE)('%s: запущена и активна по таблице', (status, want) => {
    expect(isRunning(status)).toBe(want.running)
    expect(isActive(status)).toBe(want.active)
  })

  it('countRunning считает только запущенные (шапка и группы — одна функция)', () => {
    const all = TABLE.map(([status]) => ({ status }))
    expect(countRunning(all)).toBe(4)
    expect(countRunning([])).toBe(0)
    expect(countRunning([{ status: 'crashed' }, { status: 'conflict' }, { status: 'stopped' }])).toBe(0)
    expect(countRunning([{ status: 'running' }, { status: 'running' }, { status: 'docker-down' }])).toBe(2)
  })
})

// Номер порта — ссылка, только если порт слушается и это, скорее всего, HTTP (журнал спеки, «Номер порта — ссылка»)
const LIVE: Status[] = ['running', 'unhealthy', 'running-foreign', 'conflict']
const ALL: Status[] = TABLE.map(([status]) => status)

describe('portUrl', () => {
  it.each(ALL)('process в статусе %s: ссылка только у живого порта', (status) => {
    expect(portUrl({ port: 7722, kind: 'process', status })).toBe(LIVE.includes(status) ? 'http://localhost:7722' : undefined)
  })

  it.each(['docker', 'reserved'] as Kind[])('%s — никогда не ссылка: базы, очереди и брони', (kind) => {
    for (const status of ALL) expect(portUrl({ port: 5432, kind, status })).toBeUndefined()
  })

  it('вне реестра и системное: процесс — ссылка, контейнер — нет', () => {
    expect(portUrl({ port: 5173 })).toBe('http://localhost:5173')
    expect(portUrl({ port: 7725, container: undefined })).toBe('http://localhost:7725')
    expect(portUrl({ port: 5432, container: 'pg' })).toBeUndefined()
  })
})

describe('foreignKey', () => {
  it('контейнер важнее pid; префикс не пересекается с ключами служб «проект/служба»', () => {
    expect(foreignKey({ container: 'db', pid: 10, port: 5432 })).toBe('foreign:db:5432')
    expect(foreignKey({ pid: 10, port: 7725 })).toBe('foreign:10:7725')
  })
})
