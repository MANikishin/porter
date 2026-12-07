// DOM-free: the root unit tests check it (tests/web/usage.test.ts).
// CPU and RAM of a service, a foreign row or a project (spec §7.7), in fixed-width cells: each format has a
// widest form that sets the cell's width, so the cells stand in one column in every row.

/** Percent of one core: "3.2%" under 10, "13%" above; at most 5 characters ("1600%"). Empty when not collected. */
export function formatCpu(cpu: number | undefined): string {
  if (cpu === undefined) return ''
  if (cpu < 0.05) return '0%'
  const tenth = Math.round(cpu * 10) / 10
  if (tenth < 10) return `${tenth.toFixed(1)}%`
  return `${Math.min(Math.round(cpu), 9999)}%`
}

/** Resident memory: "187M" up to 999M, then "1.3G" under 10G and "64G" above; at most 4 characters. */
export function formatRam(bytes: number | undefined): string {
  if (bytes === undefined) return ''
  if (bytes === 0) return '0M'
  const mb = bytes / (1024 * 1024)
  if (mb < 1) return '<1M'
  if (Math.round(mb) <= 999) return `${Math.round(mb)}M`
  const gb = mb / 1024
  const tenth = Math.round(gb * 10) / 10
  if (tenth < 10) return `${tenth.toFixed(1)}G`
  return `${Math.min(Math.round(gb), 999)}G`
}
