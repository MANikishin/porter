// Модуль без DOM: его проверяют модульные тесты корня (tests/web/activity.test.ts)
import type { ForeignView, ServiceView, Status } from './snapshot.ts'

// Запущенные — то, что шапка и заголовки групп считают в «запущено/всего»
const RUNNING: readonly Status[] = ['running', 'starting', 'unhealthy', 'running-foreign']
// Активные — живое или требующее внимания: фильтр «только активные» показывает их.
// Решает статус, а не вид службы: бронь с чужим держателем видна, бронь «стоит» — нет
const ACTIVE: readonly Status[] = [...RUNNING, 'conflict', 'crashed']

export const isRunning = (status: Status) => RUNNING.includes(status)
export const isActive = (status: Status) => ACTIVE.includes(status)
export const countRunning = (services: readonly { status: Status }[]) => services.filter((s) => isRunning(s.status)).length

// Порт слушается: при conflict его держит чужой — ссылка откроет держателя, и это честно
const LISTENING: readonly Status[] = ['running', 'unhealthy', 'running-foreign', 'conflict']

// Номер порта — ссылка, только если порт слушается и это, скорее всего, HTTP: служба-процесс с живым портом
// или процесс вне реестра. Docker (и в реестре, и вне его) — почти всегда базы и очереди, бронь — не наша служба
export function portUrl(e: Pick<ServiceView, 'port' | 'kind' | 'status'> | Pick<ForeignView, 'port' | 'container'>): string | undefined {
  const http = 'kind' in e ? e.kind === 'process' && LISTENING.includes(e.status) : !e.container
  return http ? `http://localhost:${e.port}` : undefined
}

// Ключ строки «вне реестра»/«системное» (разворот описания, React key); префикс — чтобы не пересечься с ключами служб
export const foreignKey = (f: Pick<ForeignView, 'container' | 'pid' | 'port'>) => `foreign:${f.container ?? f.pid}:${f.port}`
