import { useEffect, useRef } from 'react'
import { Button } from '@/components/ui/button'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'
import type { ServiceView, Status } from '@/lib/snapshot'
import { portUrl } from '@/lib/activity'
import { blurAfterMouse } from '@/lib/focus'
import { isOpenClick, MAC } from '@/lib/platform'
import { origin, statusLabel } from '@/lib/status'
import { DescCell } from './DescCell'
import { Colon, PROBLEM, StatusDot, ToggleMark } from './Marks'
import { PortCell } from './PortCell'
import { Usage } from './Usage'
import { strings } from '@/lib/strings'

// ⌘-клик открывает в браузере только то, что сейчас слушает порт.
// Расходится с portUrl (lib/activity.ts) намеренно: docker ⌘-клик открывает, а его номер не ссылка;
// у conflict номер — ссылка (на держателя), а ⌘-клик только выбирает
const OPENABLE: Status[] = ['running', 'unhealthy', 'running-foreign']

export function ServiceRow({ s, selected, expanded, disabled, onSelect, onToggle, onExpand }: {
  s: ServiceView
  selected: boolean
  expanded: boolean
  disabled: boolean
  onSelect: () => void
  onToggle: () => void
  onExpand: () => void
}) {
  const label = statusLabel(s)
  const action = s.canStop ? 'stop' : s.canStart ? 'start' : undefined
  const url = s.kind !== 'reserved' && OPENABLE.includes(s.status) ? `http://localhost:${s.port}` : undefined
  const ref = useRef<HTMLDivElement>(null)
  // Выбор с клавиатуры не должен уводить строку за край прокрутки
  useEffect(() => {
    if (selected) ref.current?.scrollIntoView({ block: 'nearest' })
  }, [selected])
  return (
    <div
      ref={ref}
      data-testid="row"
      data-key={s.key}
      data-origin={origin(s)}
      aria-current={selected || undefined}
      data-selected={selected || undefined}
      // ⌘-click on macOS, Ctrl-click elsewhere (lib/platform.ts)
      onClick={(e) => (isOpenClick(e, MAC) && url ? void window.open(url, '_blank', 'noopener') : onSelect())}
      // Строка ровно 20 px: волосяная линия сверху входит в высоту (19 + 1). items-start и первая строка 19 px
      // у точки, порта и кнопки: развёрнутое описание растит строку вниз, индикаторы остаются на первой строке.
      // Optical centre of every item at 9.5 px of that line: the dot (7 px, 6 above and below), the button (17 px, 1 px above and below on whole pixels; an 18 px one sat at 0.5, which Chromium drew 1 above and 0 below),
      // the texts by their cap height (`cap-line`)
      className="grid cursor-default grid-cols-[6px_12px_34px_6px_1fr_auto_20px] items-start gap-x-1 border-t border-border/40 px-2 data-selected:bg-secondary data-selected:shadow-[inset_0_1px_0_var(--accent),inset_0_-1px_0_var(--accent)]"
    >
      <span />
      <Tooltip>
        <TooltipTrigger asChild>
          <StatusDot status={s.status} aria-label={label} />
        </TooltipTrigger>
        <TooltipContent>{label}{s.holder ? ` · ${s.holder}` : ''}</TooltipContent>
      </Tooltip>
      <PortCell port={s.port} url={portUrl(s)} />
      <Colon />
      <DescCell title={s.title} expanded={expanded} onExpand={onExpand}>{s.title}</DescCell>
      <Usage cpu={s.cpu} rss={s.rss} />
      {action ? (
        <Button
          data-testid="toggle"
          size="icon"
          variant="outline"
          aria-label={action === 'stop' ? strings.row.stop(s.key) : strings.row.start(s.key)}
          disabled={disabled}
          className="mt-px size-[17px] justify-self-end"
          // Щелчок не выбирает строку; после щелчка мышью фокус снимается — Enter не нажмёт ■/▶ повторно (lib/focus.ts)
          onClick={(e) => (e.stopPropagation(), blurAfterMouse(e), onToggle())}
        >
          <ToggleMark action={action} />
        </Button>
      ) : (
        <span data-testid="toggle" aria-hidden className="mt-px size-[17px] justify-self-end" />
      )}
      {s.problem && (
        <span data-testid="problem" className={PROBLEM}>
          {s.problem}
        </span>
      )}
    </div>
  )
}
