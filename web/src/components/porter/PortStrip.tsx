import { Fragment } from 'react'
import type { Snapshot } from '@/lib/snapshot'
import { strings } from '@/lib/strings'
import { stripRanges } from '@/lib/strip'
import { StripCell, stripState } from './Marks'

// The map of the user's own blocks (spec §8): one cell per port, computed from the registry's blocks, not v0.1's
// fixed 7600–7729. Runs of blocks that are not adjacent are separated by a wider gap. No blocks — no strip
export function PortStrip({ snap }: { snap: Snapshot }) {
  const ranges = stripRanges(snap.projects, snap.blockSize)
  if (ranges.length === 0) return null
  const status = new Map(snap.services.map((s) => [s.port, s.status]))
  return (
    <div data-testid="port-strip" aria-label={strings.portMap(ranges)} className="mx-2 my-1 flex gap-[2px]">
      {ranges.map((r, i) => {
        const cells = []
        for (let p = r.from; p <= r.to; p++) cells.push(<StripCell key={p} data-strip-port={p} title={String(p)} state={stripState(status.get(p))} />)
        return (
          <Fragment key={r.from}>
            {i > 0 && <span data-testid="strip-gap" aria-hidden className="w-1.5 shrink-0" />}
            {cells}
          </Fragment>
        )
      })}
    </div>
  )
}
