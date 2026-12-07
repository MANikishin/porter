import { strings } from '@/lib/strings'
import { formatCpu, formatRam } from '@/lib/usage'

// CPU and RAM cells of a row or a group header. Widths are fixed by the widest value ("1600%", "999M"), so the
// cells stand in one column in every row and every header, whatever the numbers (the rule on aligned indicators).
// Rows and headers end the same way — these cells, a 4 px gap, then the 20 px button column — so the x matches
export function Usage({ cpu, rss }: { cpu?: number; rss?: number }) {
  return (
    <span className="flex shrink-0 gap-1 font-mono text-[10px] font-normal text-muted-foreground tabular-nums">
      <span data-testid="cpu" title={cpu === undefined ? undefined : strings.usage.cpu} className="cap-line w-[5ch] text-right">{formatCpu(cpu)}</span>
      <span data-testid="ram" title={rss === undefined ? undefined : strings.usage.ram} className="cap-line w-[4ch] text-right">{formatRam(rss)}</span>
    </span>
  )
}
