import type { ComponentProps } from 'react'
import { ChevronRight, CircleHelp, Pencil, SquareExclamationPoint } from 'lucide-react'
import { SEARCH_KEY } from '@/lib/platform'
import { cn } from 'cn'
import { Badge } from '@/components/ui/badge'
import type { Status } from '@/lib/snapshot'
import { STATUS } from '@/lib/status'

// The panel's small marks, one component each, used by the rows and by the legend (Legend.tsx), so the legend
// shows exactly what the rows show: a change of a mark changes both

/** A service's status dot; extra props (a tooltip trigger's) pass through. */
export function StatusDot({ status, className, ...props }: { status: Status } & ComponentProps<typeof Badge>) {
  return (
    <Badge
      data-testid="dot"
      data-status={status}
      role="img"
      variant="outline"
      className={cn('mt-[6px] size-[7px] justify-self-center rounded-full border-0 p-0', STATUS[status].dot, className)}
      {...props}
    />
  )
}

/** The disclosure chevron of every group header (projects, "system", an activity): one ChevronRight that turns 90° to
 * point down when open, transform only, 150 ms, not animated under reduced motion. 10 px, its colour the header's. */
export function Chevron({ open, className }: { open: boolean; className?: string }) {
  return (
    <ChevronRight
      data-testid="chevron"
      aria-hidden="true"
      className={cn('size-2.5 shrink-0 transition-transform duration-150 ease-out motion-reduce:transition-none', open && 'rotate-90', className)}
    />
  )
}

/** A status dot of the header (the registry, Docker): a 7 px circle like the rows' dots, 9 px above and below. */
export function HeaderDot({ ok, className, ...props }: { ok: boolean } & ComponentProps<'span'>) {
  return <span data-testid="header-dot" className={cn('block size-[7px] shrink-0 rounded-full', ok ? 'bg-status-ok' : 'bg-status-error', className)} {...props} />
}

/** "3/6" of the header: services running of all the registry's services, centred by its cap height. */
export function RunningCount({ running, total, className, ...props }: { running: number; total: number } & ComponentProps<'span'>) {
  return <span data-testid="header-running" className={cn('cap-line font-mono text-[11px] text-muted-foreground', className)} {...props}>{running}/{total}</span>
}

/** Crashed services in the header: lucide's square with "!" (its corner set to the panel's 2 px; the dot of the "!"
 * kept by a square cap, since lines end butt), then the number, in the error colour. */
export function CrashedMark({ count, className, ...props }: { count: number } & ComponentProps<'span'>) {
  return (
    <span data-testid="header-crashed" className={cn('flex shrink-0 items-center gap-1 font-mono text-[11px] text-status-error', className)} {...props}>
      <SquareExclamationPoint aria-hidden="true" className="size-3 [&_line]:[stroke-linecap:square] [&_rect]:[rx:4px]" />
      <span className="cap-line">{count}</span>
    </span>
  )
}

/** The icons of the header's buttons: the pencil of the edit sheet and the "?" of the legend, 13 px, muted: 4 px from each edge of the 21 px buttons, on whole pixels. */
export const EditIcon = () => <Pencil aria-hidden="true" className="size-[13px] text-muted-foreground" />
export const HelpIcon = () => <CircleHelp aria-hidden="true" className="size-[13px] text-muted-foreground" />

/** The search key as the header's button shows it: ⌘K on macOS, Ctrl K elsewhere (lib/platform.ts), its cap height
 * centred in the 21 px button. */
export function SearchKey() {
  return <span data-testid="search-key" className="cap-line font-mono text-[11px] text-muted-foreground [--cap-line:21px]">{SEARCH_KEY.label}</span>
}

/** ▶ and ■ of the rows' buttons: filled shapes with straight cuts, as the wordmark's strokes end (variant B). 7 px, an
 * odd size like the 17 px button, so it stands 5 px from each edge on whole pixels; ■ fills it, ▶ fills its height
 * with its upright edge on a pixel, the bounding box half a pixel right of the middle as a triangle's mass asks. */
export function ToggleMark({ action, className }: { action: 'start' | 'stop'; className?: string }) {
  return (
    <svg viewBox="0 0 7 7" aria-hidden="true" focusable="false" data-mark={action} className={cn('size-[7px]', className)}>
      {action === 'stop'
        ? <rect data-fill width="7" height="7" rx="1" className="fill-foreground stroke-none" />
        : <path data-fill d="M1 0L7 3.5L1 7Z" className="fill-foreground stroke-none" />}
    </svg>
  )
}

/** The problem line under a row (a crashed service's error, a port on the avoid list): the 20 px band under the first
 * line (the rows' grid has no row gap), the text's cap height centred in it, as much room above as below. */
export const PROBLEM = 'col-start-3 col-end-8 truncate text-[10px] text-status-error cap-line [--cap-line:20px]'

/** The ":" of "host:port" between a row's port and its service, in its own 6 px cell of the rows' grid. Centred by its
 * ink, which spans the baseline to the x-height (`ex-line`), so it sits on the cap line of the port beside it. */
export function Colon() {
  return <span data-testid="colon" aria-hidden="true" className="ex-line text-center text-muted-foreground">:</span>
}

/** A group or section heading in mono caps with tracking; the original casing stays in the accessible name and tooltip.
 * `line`: a heading in a 19 px line of the list (group headers), centred by its cap height (`cap-line`); the trim reads
 * the block's own font, so the font goes on the block too. */
const CAPS = 'font-mono text-[10px] tracking-[0.08em] uppercase'
export function Caps({ children, className, line = false }: { children: string; className?: string; line?: boolean }) {
  return (
    <span className={cn('min-w-0 truncate', line && cn('cap-line block', CAPS))}>
      <span data-testid="caps" aria-hidden="true" title={children} className={cn(CAPS, className)}>{children}</span>
      <span className="sr-only">{children}</span>
    </span>
  )
}

/** A section title inside an overlay (legend, edit sheet): a thin accent rule above it, the same placement everywhere.
 * Never in the list itself, where accent lines would compete with the status colours (author, 2026-12-05). */
export const SECTION_TITLE = 'block w-full border-t border-accent pt-2 font-bold'

/** The dot of a row outside the registry: a ring for a foreign process, a red square for a port on the avoid list. */
export function ForeignDot({ avoid, label, className }: { avoid: boolean; label: string; className?: string }) {
  return (
    <span
      data-testid="dot"
      data-foreign={avoid ? 'avoid' : 'process'}
      role="img"
      aria-label={label}
      className={cn('mt-[6px] size-[7px] justify-self-center rounded-full', avoid ? 'rounded-[1px] bg-status-error' : 'ring-2 ring-inset ring-status-foreign', className)}
    />
  )
}

/** What a port strip cell shows: listening, failed (crashed or held by another), registered and stopped, or free. */
export type StripState = 'listening' | 'failed' | 'stopped' | 'free'

export function stripState(status: Status | undefined): StripState {
  if (status === undefined) return 'free'
  if (status === 'crashed' || status === 'conflict') return 'failed'
  if (status === 'stopped') return 'stopped'
  return 'listening'
}

const STRIP: Record<StripState, string> = {
  listening: 'bg-foreground',
  failed: 'bg-status-error',
  stopped: 'ring-1 ring-inset ring-border',
  free: 'bg-border/30',
}

export function StripCell({ state, className, ...props }: { state: StripState } & ComponentProps<'i'>) {
  return <i data-strip-state={state} className={cn('h-1.5 flex-1 rounded-[1px]', STRIP[state], className)} {...props} />
}
