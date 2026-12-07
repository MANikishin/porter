import type { ReactElement } from 'react'
import { Button } from '@/components/ui/button'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'
import { blurAfterMouse } from '@/lib/focus'
import { countRunning } from '@/lib/activity'
import { SEARCH_KEY } from '@/lib/platform'
import { crashedTip, dockerTip, registryTip, runningTip, type Tip } from '@/lib/header'
import { Legend } from './Legend'
import { CrashedMark, EditIcon, HeaderDot, RunningCount, SearchKey } from './Marks'
import type { Snapshot } from '@/lib/snapshot'
import { strings } from '@/lib/strings'
import { Wordmark } from './Wordmark'

// A header item with its tooltip (author, 2026-12-05): a title and a few lines (lib/header.ts), mono for paths, keys
// and error lines. The item takes focus, so the keyboard opens the tooltip too; its accessible name is the title
function WithTip({ tip, children }: { tip: Tip; children: ReactElement }) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>{children}</TooltipTrigger>
      <TooltipContent data-testid="header-tip" align="start" className="max-w-[260px] rounded-sm px-2 py-1.5 font-sans text-[11px]">
        <span data-testid="tip-lines" className="flex min-w-0 flex-col gap-0.5">
          <b className="font-semibold">{tip.title}</b>
          {tip.lines.map((l, i) => <span key={i} className={l.mono ? 'font-mono text-[10px] break-all' : undefined}>{l.text}</span>)}
        </span>
      </TooltipContent>
    </Tooltip>
  )
}

// role="img" with the tooltip's title as the name: the visible dot, "3/6" or "! 1" alone says too little
const TRIGGER = 'cursor-default outline-none focus-line'

export function Header({ snap, offline, onSearch, onEdit }: { snap: Snapshot; offline: boolean; onSearch: () => void; onEdit: () => void }) {
  const registry = registryTip(snap)
  const docker = dockerTip(snap)
  const running = runningTip(snap.services)
  const crashed = crashedTip(snap)
  return (
    // Every item's optical centre on the middle of the 25 px under the header's line (author, 2026-12-05): the wordmark,
    // the dots and the buttons by their box, the texts by their cap height in a 25 px `cap-line`, ⌘K by a trimmed span
    <header className="flex h-[26px] items-center gap-2 border-b border-foreground px-2 [--cap-line:25px]">
      {/* 16 px tall: cap height 12 px of the 26 px header, 82 px wide in the 320 px column */}
      <Wordmark className="h-4" />
      {/* Circles, as the rows' dots: a "●" character stood where its font put it, not on the header's middle */}
      <WithTip tip={registry}><HeaderDot ok={snap.registry.ok} role="img" tabIndex={0} aria-label={registry.title} className={TRIGGER} /></WithTip>
      <WithTip tip={docker}><HeaderDot ok={snap.dockerOk} role="img" tabIndex={0} aria-label={docker.title} className={TRIGGER} /></WithTip>
      <WithTip tip={running}>
        <RunningCount running={countRunning(snap.services)} total={snap.services.length} role="img" tabIndex={0} aria-label={running.title} className={TRIGGER} />
      </WithTip>
      {snap.crashed > 0 && <WithTip tip={crashed}><CrashedMark count={snap.crashed} role="img" tabIndex={0} aria-label={crashed.title} className={TRIGGER} /></WithTip>}
      {/* Живая область всегда в дереве: пустая — только визуально скрыта, иначе появление метки не озвучится */}
      <span role="status" className={offline ? 'cap-line truncate whitespace-nowrap text-status-error' : 'sr-only'}>{offline ? strings.header.offline : ''}</span>
      <Button
        variant="ghost"
        size="icon-xs"
        aria-label={strings.edit.open}
        aria-keyshortcuts="E"
        title={strings.edit.open}
        onClick={(e) => (blurAfterMouse(e), onEdit())}
        className="ml-auto size-[21px] text-muted-foreground"
      >
        <EditIcon />
      </Button>
      <Legend />
      <Button
        variant="ghost"
        size="xs"
        aria-label={strings.header.search(SEARCH_KEY.label)}
        aria-keyshortcuts={SEARCH_KEY.aria}
        onClick={onSearch}
        className="h-[21px] px-1 font-normal"
      >
        {/* The text in a block of its own: a button centres its line box, the trim centres the cap height */}
        <SearchKey />
      </Button>
    </header>
  )
}
