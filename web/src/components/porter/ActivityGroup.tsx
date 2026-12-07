import type { ReactNode } from 'react'
import { cn } from 'cn'
import { blurAfterMouse } from '@/lib/focus'
import type { ActivityView } from '@/lib/snapshot'
import { strings } from '@/lib/strings'
import { Chevron } from './Marks'

// The groups' own chevron, in the muted colour of the activity's title (author, 2026-12-05: a familiar sign without
// noise, replacing the wordmark's "[:]"). 10 px in the 19 px line: 4.5 px above and below, on the rows' dots (9.5 px)
function ActivityIcon({ collapsed }: { collapsed: boolean }) {
  return (
    <span data-testid="activity-icon" className="mt-[4.5px] flex size-[10px] justify-self-center text-muted-foreground">
      <Chevron open={!collapsed} />
    </span>
  )
}

// An open activity inside its project (spec §8): a sub-header with the activity's title and the day it was
// opened, then its services. The sub-header uses the rows' grid, and starts where the rows start (author, 2026-12-05):
// its icon stands in the status-dot column, the title at the port column, the date ends where the CPU/RAM cells end.
// With `onToggle` it is a button that collapses the activity's rows (the legend draws it without one)
export function ActivityGroup({ activity, collapsed = false, onToggle, children }: {
  activity: ActivityView
  collapsed?: boolean
  onToggle?: () => void
  children: ReactNode
}) {
  const grid = 'grid h-5 w-full grid-cols-[6px_12px_34px_6px_1fr_auto_20px] items-start gap-1 border-t border-border/40 px-2 text-left font-normal'
  const content = (
    <>
      <span className="col-start-2"><ActivityIcon collapsed={collapsed} /></span>
      <span data-testid="activity-title" className="cap-line col-start-3 col-end-6 truncate font-sans font-medium text-muted-foreground">{activity.title}</span>
      <span data-testid="activity-opened" className="cap-line font-mono text-[10px] text-muted-foreground tabular-nums">
        {activity.opened}
      </span>
    </>
  )
  const tooltip = strings.activity.tooltip(activity.id, activity.opened)
  return (
    <div role="group" aria-label={strings.activity.label(activity.title)} data-activity={activity.id}>
      {onToggle ? (
        <button
          type="button"
          data-testid="activity-header"
          aria-expanded={!collapsed}
          title={tooltip}
          onClick={(e) => (blurAfterMouse(e), onToggle())}
          className={cn(grid, 'cursor-default outline-none focus-line')}
        >
          {content}
        </button>
      ) : (
        <div data-testid="activity-header" title={tooltip} className={grid}>{content}</div>
      )}
      {!collapsed && children}
    </div>
  )
}
