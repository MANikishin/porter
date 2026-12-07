import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Label } from '@/components/ui/label'
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from '@/components/ui/resizable'
import { Switch } from '@/components/ui/switch'
import { TooltipProvider } from '@/components/ui/tooltip'
import { foreignKey, isActive } from '@/lib/activity'
import { arrange, inOrder } from '@/lib/arrange'
import { blurAfterMouse } from '@/lib/focus'
import { pruneRecord, pruneSet } from '@/lib/prune'
import { api } from '@/lib/api'
import { useSnapshot } from '@/hooks/useSnapshot'
import type { ForeignView, Result, ServiceView } from '@/lib/snapshot'
import { CommandPalette } from './components/porter/CommandPalette'
import { EditSheet } from './components/porter/EditSheet'
import { ForeignGroup } from './components/porter/ForeignGroup'
import { Header } from './components/porter/Header'
import { LogPanel } from './components/porter/LogPanel'
import { PortStrip } from './components/porter/PortStrip'
import { ProjectGroup } from './components/porter/ProjectGroup'
import { StopDialog, type StopTarget } from './components/porter/StopDialog'
import { strings } from '@/lib/strings'
import { isSearchKey, MAC } from '@/lib/platform'

const ERROR_TTL_MS = 8000
const ONLY_ACTIVE_KEY = 'porter.onlyActive'

// Хранилище может быть недоступно (приватное окно, запрет сайта): тогда фильтр просто живёт до перезагрузки
function readOnlyActive() {
  try {
    return localStorage.getItem(ONLY_ACTIVE_KEY) === '1'
  } catch {
    return false
  }
}

export function App() {
  const { snap, online } = useSnapshot()
  const offline = !online
  const [selected, setSelected] = useState<string>()
  const [logKey, setLogKey] = useState<string>()
  const [palette, setPalette] = useState(false)
  const [editing, setEditing] = useState(false)
  const [confirm, setConfirm] = useState<{ target: StopTarget; run: () => Promise<Result> }>()
  const [failure, setFailure] = useState<Result>()
  const filterRef = useRef<HTMLInputElement>(null)
  const [onlyActive, setOnlyActive] = useState(readOnlyActive)
  useEffect(() => {
    try {
      localStorage.setItem(ONLY_ACTIVE_KEY, onlyActive ? '1' : '0')
    } catch {
      // см. readOnlyActive
    }
  }, [onlyActive])

  // Отказ демона виден всегда: молча не сработавшая кнопка хуже ошибки
  const act = useCallback(async (p: Promise<Result>) => {
    setFailure(undefined)
    const r = await p
    if (!r.ok) setFailure(r)
  }, [])
  useEffect(() => {
    if (!failure) return
    const t = setTimeout(() => setFailure(undefined), ERROR_TTL_MS)
    return () => clearTimeout(t)
  }, [failure])

  // Группа — по id проекта: два проекта с одинаковым названием не сливаются
  const groups = useMemo(() => {
    const m = new Map<string, { title: string; services: ServiceView[] }>()
    for (const s of snap?.services ?? []) {
      const g = m.get(s.project) ?? { title: s.projectTitle, services: [] }
      g.services.push(s)
      m.set(s.project, g)
    }
    return [...m]
  }, [snap])
  // Раскрытие групп — здесь, по id проекта, а не в ProjectGroup: группу, спрятанную фильтром, React размонтирует,
  // и своё состояние она бы потеряла. Начальное — при первом появлении проекта: раскрыта, если в ней есть
  // не остановленные службы или выбранная. Выбор (↓/↑, ⌘K, клик) внутри свёрнутой группы раскрывает её —
  // иначе выбранная строка невидима. Подстройка при рендере, а не в эффекте: без кадра со свёрнутой группой
  const [openGroups, setOpenGroups] = useState<Readonly<Record<string, boolean>>>({})
  const [seenSelected, setSeenSelected] = useState(selected)
  const patch: Record<string, boolean> = {}
  for (const [id, g] of groups) {
    if (!(id in openGroups)) patch[id] = g.services.some((s) => s.status !== 'stopped' || s.key === selected)
  }
  // Collapsed activities, by "project/activity": in memory, as the groups are. A row selected inside one opens it
  const [collapsedActs, setCollapsedActs] = useState<ReadonlySet<string>>(() => new Set())
  if (selected !== seenSelected) {
    setSeenSelected(selected)
    const s = snap?.services.find((x) => x.key === selected)
    if (s && !openGroups[s.project]) patch[s.project] = true
    const act = s?.activity === undefined ? undefined : `${s.project}/${s.activity}`
    if (act && collapsedActs.has(act)) setCollapsedActs((c) => {
      const next = new Set(c)
      next.delete(act)
      return next
    })
  }
  if (Object.keys(patch).length > 0) setOpenGroups((o) => ({ ...o, ...patch }))
  const toggleActivity = useCallback((project: string, id: string) => setCollapsedActs((prev) => {
    const next = new Set(prev)
    const k = `${project}/${id}`
    if (!next.delete(k)) next.add(k)
    return next
  }), [])
  const setGroupOpen = useCallback((id: string, open: boolean) => setOpenGroups((o) => ({ ...o, [id]: open })), [])
  // Развёрнутые описания строк: независимо друг от друга, сворачиваются только повторным щелчком
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(() => new Set())
  const toggleExpanded = useCallback((key: string) => setExpanded((prev) => {
    const next = new Set(prev)
    if (!next.delete(key)) next.add(key)
    return next
  }), [])
  // Ключи исчезнувших служб, строк «вне реестра» и проектов не копятся: пришёл снимок — состояние по нему
  useEffect(() => {
    if (!snap) return
    const rows = new Set([...snap.services.map((s) => s.key), ...[...snap.foreign, ...snap.system].map(foreignKey)])
    setExpanded((e) => pruneSet(e, rows))
    setOpenGroups((o) => pruneRecord(o, new Set(snap.services.map((s) => s.project))))
    setCollapsedActs((c) => pruneSet(c, new Set(snap.activities.map((a) => `${a.project}/${a.id}`))))
  }, [snap])
  // Под фильтром — только активные строки; группа без них не показывается. Счётчики групп считают все службы
  // Activities are sub-groups of their project, drawn after its own rows (lib/arrange.ts): rows are in drawn order
  const shown = useMemo(
    () => groups
      .map(([id, g]) => {
        const arranged = arrange(
          onlyActive ? g.services.filter((s) => isActive(s.status)) : g.services,
          snap?.activities.filter((a) => a.project === id) ?? [],
          !onlyActive,
        )
        // ↑↓ walk only what is drawn: the rows of a collapsed activity are not
        const walk = { ...arranged, activities: arranged.activities.map((a) => (collapsedActs.has(`${id}/${a.activity.id}`) ? { ...a, rows: [] } : a)) }
        return { id, ...g, arranged, rows: inOrder(arranged), walk: inOrder(walk) }
      })
      .filter((g) => g.rows.length > 0),
    [groups, onlyActive, snap, collapsedActs],
  )
  // ↑↓ и S ходят только по видимым строкам
  const flat = useMemo(() => shown.flatMap((g) => g.walk), [shown])
  // Лог есть только у процессов: бронь и docker-служба лишь выбираются. Ищем по всем службам — ⌘K находит и скрытые фильтром
  const hasLog = useCallback((key: string | undefined) => snap?.services.some((s) => s.key === key && s.kind === 'process') ?? false, [snap])
  const pick = useCallback((k: string) => {
    setSelected(k)
    if (hasLog(k)) setLogKey(k)
  }, [hasLog])
  // ⌘K находит и скрытые фильтром службы: выбор такой выключает фильтр, иначе выбранная строка невидима
  const pickFromPalette = useCallback((k: string) => {
    if (onlyActive && !flat.some((s) => s.key === k)) setOnlyActive(false)
    pick(k)
  }, [onlyActive, flat, pick])

  // Без потока снимок устарел: действие по нему могло бы ударить не туда, куда смотрит пользователь
  const toggle = useCallback((s: ServiceView) => {
    if (offline) return
    if (s.canStop && s.stopNeedsConfirm) {
      // Порт службы держит чужой: контейнер останавливается через docker, процесс — по pid
      const target: StopTarget = { title: s.key, port: s.port, command: s.holder ?? '', pid: s.pid, container: s.container }
      if (s.container) {
        const container = s.container
        setConfirm({ target, run: () => api.stopForeign({ container }) })
      } else if (s.pid !== undefined) {
        const pid = s.pid
        setConfirm({ target, run: () => api.stopForeign({ pid }) })
      } else setFailure({ ok: false, error: strings.errors.unknownHolder(s.port) })
    } else if (s.canStop) void act(api.stop(s.key))
    else if (s.canStart) void act(api.start(s.key))
  }, [act, offline])
  const stopForeign = useCallback((f: ForeignView) => {
    if (offline) return
    setConfirm({
      target: { title: f.container ?? f.command, port: f.port, command: f.command, cwd: f.cwd, pid: f.pid, pgid: f.pgid, container: f.container },
      run: () => api.stopForeign(f.container ? { container: f.container } : { pid: f.pid! }),
    })
  }, [offline])

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement
      // Пока открыт диалог или фокус в поле ввода, клавиши принадлежат им — иначе «s» за диалогом остановит соседа
      if (palette || confirm || editing || t.closest('input, textarea, [contenteditable="true"], [data-slot="popover-content"]')) return
      // Буквы и «/» — по физической клавише (e.code): в русской раскладке e.key даёт «ы», «л», «.»
      // ⌘K on macOS, Ctrl+K on Windows and Linux (lib/platform.ts)
      if (isSearchKey(e, MAC)) return (e.preventDefault(), setPalette(true))
      if (e.metaKey || e.ctrlKey || e.altKey) return
      // Стрелки — режим списка: фокус с кнопки или ссылки снимается, и следующий Enter — «лог выбранной»,
      // а не нажатие кнопки, оставшейся в фокусе (после Tab или отменённого диалога остановки)
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        const a = document.activeElement
        if (a instanceof HTMLElement && a.matches('button, a')) a.blur()
      }
      // Enter на сфокусированной кнопке или ссылке — её нажатие, а не лог выбранной строки: номер порта, ▶/■
      // и описание (кнопка-переключатель разворота; её щелчок сам всплывает к строке — выбор и лог).
      // В фокусе они только с клавиатуры: после щелчка мышью фокус снимается (lib/focus.ts)
      if (e.key === 'Enter' && t.closest('button, a')) return
      const i = flat.findIndex((s) => s.key === selected)
      // Выбранная, но спрятанная фильтром строка — как и для S: Enter не открывает лог невидимой строки
      const visible = i >= 0
      if (e.key === 'ArrowDown') setSelected(flat[Math.min(i + 1, flat.length - 1)]?.key)
      else if (e.key === 'ArrowUp') setSelected(flat[Math.max(i - 1, 0)]?.key)
      else if (e.key === 'Enter' && visible) pick(flat[i].key)
      else if (e.code === 'KeyA' && !e.shiftKey) setOnlyActive((v) => !v)
      else if (e.code === 'KeyE' && !e.shiftKey) setEditing(true)
      else if (e.code === 'KeyS' && visible) toggle(flat[i])
      else if (e.code === 'Slash') {
        e.preventDefault()
        if (!logKey && hasLog(selected)) setLogKey(selected)
        setTimeout(() => filterRef.current?.focus(), 0)
      } else return
      e.preventDefault()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [flat, selected, logKey, toggle, palette, confirm, editing, pick, hasLog])

  if (!snap) return <div className="p-2 text-muted-foreground">{strings.waiting}</div>

  return (
    <TooltipProvider delayDuration={300}>
      <div className="flex h-dvh flex-col">
        <Header snap={snap} offline={offline} onSearch={() => setPalette(true)} onEdit={() => setEditing(true)} />
        {/* Живая область всегда в дереве доступности: пустая — только визуально скрыта, иначе первое сообщение не озвучится */}
        <p role="status" data-testid="action-error" title={failure?.detail} className={failure ? 'truncate border-b border-border px-2 leading-5 text-status-error' : 'sr-only'}>
          {failure?.error ?? ''}
        </p>
        <PortStrip snap={snap} />
        <div className="flex h-5 items-center border-t border-border px-2">
          <Switch id="only-active" size="sm" checked={onlyActive} onCheckedChange={setOnlyActive} onClick={blurAfterMouse} aria-keyshortcuts="A" />
          <Label htmlFor="only-active" className="ml-2 text-muted-foreground peer-data-checked:text-foreground">{strings.onlyActive}</Label>
          <span aria-hidden className="ml-auto font-mono text-[10px] text-muted-foreground">A</span>
        </div>
        {/* Список всегда в одной позиции дерева: открытие лога не пересоздаёт его и не сбрасывает раскрытые группы */}
        <ResizablePanelGroup orientation="vertical" className="min-h-0 flex-1">
          <ResizablePanel id="list-panel" defaultSize="65%" minSize="25%">
            <div data-testid="list" className="h-full overflow-auto">
              {shown.map((g) => (
                <ProjectGroup
                  key={g.id}
                  title={g.title}
                  usage={snap.projects.find((p) => p.id === g.id)}
                  services={g.services}
                  arranged={g.arranged}
                  open={openGroups[g.id] ?? false}
                  forceOpen={onlyActive}
                  selected={selected}
                  expanded={expanded}
                  collapsedActivities={new Set([...collapsedActs].filter((k) => k.startsWith(`${g.id}/`)).map((k) => k.slice(g.id.length + 1)))}
                  disabled={offline}
                  onOpenChange={(open) => setGroupOpen(g.id, open)}
                  onSelect={pick}
                  onToggle={toggle}
                  onExpand={toggleExpanded}
                  onToggleActivity={(id) => toggleActivity(g.id, id)}
                />
              ))}
              <ForeignGroup foreign={snap.foreign} system={snap.system} onlyActive={onlyActive} expanded={expanded} disabled={offline} onStop={stopForeign} onExpand={toggleExpanded} />
            </div>
          </ResizablePanel>
          {logKey && (
            <>
              <ResizableHandle />
              <ResizablePanel id="log-panel" defaultSize="35%" minSize="15%">
                <LogPanel logKey={logKey} filterRef={filterRef} onClose={() => setLogKey(undefined)} />
              </ResizablePanel>
            </>
          )}
        </ResizablePanelGroup>
      </div>
      <EditSheet open={editing} onOpenChange={setEditing} snap={snap} initialKey={selected} disabled={offline} />
      <CommandPalette open={palette} onOpenChange={setPalette} snap={snap} onPick={pickFromPalette} />
      <StopDialog target={confirm?.target} disabled={offline} onCancel={() => setConfirm(undefined)} onConfirm={() => { if (confirm) void act(confirm.run()); setConfirm(undefined) }} />
    </TooltipProvider>
  )
}
