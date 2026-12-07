import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible'
import { countRunning } from '@/lib/activity'
import { blurAfterMouse } from '@/lib/focus'
import type { Arranged } from '@/lib/arrange'
import type { ProjectView, ServiceView } from '@/lib/snapshot'
import { ActivityGroup } from './ActivityGroup'
import { GroupTail } from './GroupTail'
import { Caps, Chevron } from './Marks'
import { ServiceRow } from './ServiceRow'

// services — все службы группы (счётчик и порт блока), rows — показанные строки (под фильтром — только активные).
// Раскрытие хранит App по id проекта: группа, которую фильтр спрятал и вернул, помнит, как её оставили
export function ProjectGroup({ title, usage, services, arranged, open, forceOpen, selected, expanded, collapsedActivities, disabled, onOpenChange, onSelect, onToggle, onExpand, onToggleActivity }: {
  title: string
  /** The project's summed CPU and RAM (spec §7.7). */
  usage?: ProjectView
  services: ServiceView[]
  /** The shown rows: the project's own, then each open activity with its rows. */
  arranged: Arranged<ServiceView>
  open: boolean
  forceOpen: boolean
  selected?: string
  expanded: ReadonlySet<string>
  /** Ids of this project's activities whose rows are collapsed. */
  collapsedActivities: ReadonlySet<string>
  disabled: boolean
  onOpenChange: (open: boolean) => void
  onSelect: (key: string) => void
  onToggle: (s: ServiceView) => void
  onExpand: (key: string) => void
  onToggleActivity: (id: string) => void
}) {
  // Под фильтром группа раскрыта принудительно: показаны только активные строки, прятать нечего.
  // Заголовок тогда выключен (disabled): кнопка, которая ничего не делает, не должна ловить Tab и щелчок;
  // aria-expanded остаётся true, вид — как у раскрытой группы, без приглушения.
  // Своё состояние раскрытия не трогаем — после выключения фильтра группа вернётся к нему
  const shown = forceOpen || open
  const row = (s: ServiceView) => (
    <ServiceRow
      key={s.key}
      s={s}
      selected={selected === s.key}
      expanded={expanded.has(s.key)}
      disabled={disabled}
      onSelect={() => onSelect(s.key)}
      onToggle={() => onToggle(s)}
      onExpand={() => onExpand(s.key)}
    />
  )
  return (
    <Collapsible open={shown} disabled={forceOpen} onOpenChange={forceOpen ? undefined : onOpenChange}>
      <CollapsibleTrigger data-testid="group-header" onClick={blurAfterMouse} className="flex h-5 w-full items-center gap-1.5 border-t border-border px-2 font-bold data-[state=closed]:font-medium data-[state=closed]:text-muted-foreground">
        <Chevron open={shown} />
        <Caps line>{title}</Caps>
        <GroupTail port={services[0]?.port} running={countRunning(services)} total={services.length} cpu={usage?.cpu} rss={usage?.rss} />
      </CollapsibleTrigger>
      <CollapsibleContent>
        {arranged.plain.map(row)}
        {arranged.activities.map((g) => (
          <ActivityGroup key={g.activity.id} activity={g.activity} collapsed={collapsedActivities.has(g.activity.id)} onToggle={() => onToggleActivity(g.activity.id)}>
            {g.rows.map(row)}
          </ActivityGroup>
        ))}
      </CollapsibleContent>
    </Collapsible>
  )
}
