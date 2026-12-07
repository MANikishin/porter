// DOM-free: the root unit tests check it (tests/web/strip.test.ts).
// The port strip covers the user's own blocks (spec §8): each project's `blocks` are first ports of
// `blockSize` ports. Overlapping and adjacent blocks merge, so the strip has one run per stretch of ports.

export interface PortRange { from: number; to: number }

export function stripRanges(projects: readonly { blocks: readonly number[] }[], blockSize: number): PortRange[] {
  const blocks = projects.flatMap((p) => p.blocks).sort((a, b) => a - b)
  const ranges: PortRange[] = []
  for (const first of blocks) {
    const to = Math.min(first + blockSize - 1, 65535)
    const last = ranges.at(-1)
    if (last && first <= last.to + 1) last.to = Math.max(last.to, to)
    else ranges.push({ from: first, to })
  }
  return ranges
}
