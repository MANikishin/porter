import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible'
import { foreignKey, portUrl } from '@/lib/activity'
import { blurAfterMouse } from '@/lib/focus'
import type { ForeignView } from '@/lib/snapshot'
import { DescCell } from './DescCell'
import { Caps, Chevron, Colon, ForeignDot, PROBLEM, ToggleMark } from './Marks'
import { GroupTail } from './GroupTail'
import { PortCell } from './PortCell'
import { Usage } from './Usage'
import { strings } from '@/lib/strings'

// Сетка та же, что у ServiceRow (и items-start с первой строкой 19 px): значок, порт и кнопка стоят в тех же колонках
// во всех видах строк и не съезжают вниз в развёрнутой строке
function Row({ f, expanded, onExpand, disabled, onStop }: { f: ForeignView; expanded: boolean; onExpand: () => void; disabled?: boolean; onStop?: () => void }) {
  const name = f.container ?? f.command
  const guess = f.guess ? strings.foreign.looksLike(f.guess) : ''
  return (
    <div data-port={f.port} className="grid grid-cols-[6px_12px_34px_6px_1fr_auto_20px] items-start gap-x-1 border-t border-border/40 px-2">
      <span />
      <ForeignDot avoid={Boolean(f.avoid)} label={f.avoid ? strings.foreign.avoid : strings.foreign.process} />
      <PortCell port={f.port} url={portUrl(f)} />
      <Colon />
      <DescCell title={name + guess} expanded={expanded} onExpand={onExpand}>
        {name}
        {guess ? <span className="text-muted-foreground">{guess}</span> : null}
      </DescCell>
      <Usage cpu={f.cpu} rss={f.rss} />
      {/* Фокус снимается до открытия диалога: отменённый диалог возвращает фокус туда, где он был, — не на ■ */}
      {onStop ? (
        <Button data-testid="toggle" size="icon" variant="outline" aria-label={strings.foreign.stop(f.container ?? f.pid)} disabled={disabled} className="mt-px size-[17px] justify-self-end" onClick={(e) => (blurAfterMouse(e), onStop())}>
          <ToggleMark action="stop" />
        </Button>
      ) : (
        <span data-testid="toggle" aria-hidden className="mt-px size-[17px] justify-self-end" />
      )}
      {f.avoid && <span data-testid="problem" className={PROBLEM}>{strings.foreign.avoidProblem(f.avoid)}</span>}
    </div>
  )
}

// Все записи обеих групп — слушающие порты, поэтому счётчик «n/n».
// Под фильтром «только активные» «системное» скрыто целиком — в нём нет кнопок и нечего делать,
// а пустое «вне реестра» — как и пустая группа проекта: заголовок без строк под фильтром — шум
export function ForeignGroup({ foreign, system, onlyActive, expanded, disabled, onStop, onExpand }: {
  foreign: ForeignView[]
  system: ForeignView[]
  onlyActive: boolean
  expanded: ReadonlySet<string>
  disabled: boolean
  onStop: (f: ForeignView) => void
  onExpand: (key: string) => void
}) {
  const [open, setOpen] = useState(false)
  return (
    <>
      {(foreign.length > 0 || !onlyActive) && (
        <div data-testid="group-header" className="flex h-5 items-center gap-1.5 border-t border-border px-2 font-bold text-status-foreign">
          <Caps line>{strings.foreign.outside}</Caps>
          <GroupTail running={foreign.length} total={foreign.length} />
        </div>
      )}
      {foreign.map((f) => (
        <Row key={foreignKey(f)} f={f} expanded={expanded.has(foreignKey(f))} onExpand={() => onExpand(foreignKey(f))} disabled={disabled} onStop={f.canStop ? () => onStop(f) : undefined} />
      ))}
      {!onlyActive && (
        <Collapsible open={open} onOpenChange={setOpen}>
          <CollapsibleTrigger onClick={blurAfterMouse} data-testid="group-header" className="flex h-5 w-full items-center gap-1.5 border-t border-border px-2 font-medium text-muted-foreground">
            <Chevron open={open} />
            <Caps line>{strings.foreign.system}</Caps>
            <GroupTail running={system.length} total={system.length} />
          </CollapsibleTrigger>
          <CollapsibleContent>
            {system.map((f) => <Row key={foreignKey(f)} f={f} expanded={expanded.has(foreignKey(f))} onExpand={() => onExpand(foreignKey(f))} />)}
          </CollapsibleContent>
        </Collapsible>
      )}
    </>
  )
}
