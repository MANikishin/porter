import type { ReactNode } from 'react'
import { Button } from '@/components/ui/button'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import type { Status } from '@/lib/snapshot'
import { STATUS, statusLabel } from '@/lib/status'
import { OPEN_CLICK, SEARCH_KEY } from '@/lib/platform'
import { strings } from '@/lib/strings'
import { ActivityGroup } from './ActivityGroup'
import { Caps, CrashedMark, EditIcon, ForeignDot, HeaderDot, HelpIcon, RunningCount, SearchKey, SECTION_TITLE, StatusDot, StripCell, ToggleMark, type StripState } from './Marks'
import { Usage } from './Usage'

const t = strings.legend

// Every status the rows show, in words; the first two carry who started the service (lib/status.ts)
const STATUSES: { status: Status; label: string }[] = [
  { status: 'running', label: statusLabel({ status: 'running', kind: 'process' }) },
  { status: 'running-foreign', label: statusLabel({ status: 'running-foreign', kind: 'process' }) },
  ...(['starting', 'unhealthy', 'crashed', 'conflict', 'stopped', 'docker-down'] as const).map((status) => ({ status, label: STATUS[status].label })),
]
const STRIP: StripState[] = ['listening', 'failed', 'stopped', 'free']

// One line of the legend: the mark in a fixed 20 px cell (marks stand in one column), then what it means. The header's
// marks are wider ("3/6", the crashed mark, the search key): their section has a 40 px column of its own, centred
function Item({ mark, wide = false, children }: { mark: ReactNode; wide?: boolean; children: ReactNode }) {
  return (
    <li className={wide ? 'grid grid-cols-[40px_1fr] items-start gap-2' : 'grid grid-cols-[20px_1fr] items-start gap-2'}>
      <span className={wide ? 'flex h-[19px] items-center justify-center' : 'flex h-[19px] items-start justify-center'}>{mark}</span>
      <span className="leading-[19px]">{children}</span>
    </li>
  )
}

// The first section follows the popover's own border: its title carries no rule, there is nothing to separate
function Section({ title, first = false, children }: { title: string; first?: boolean; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-0.5">
      <h3 data-section-title className={first ? 'font-bold' : SECTION_TITLE}><Caps>{title}</Caps></h3>
      <ul className="flex flex-col">{children}</ul>
    </section>
  )
}

// The "?" in the header (author, 2026-12-04): what the dots, the strip cells, the columns and the groups mean, and the
// keys. A shadcn Popover: Radix gives it focus handling, Esc and the dialog role. The marks are the rows' own
// components (Marks.tsx, Usage.tsx, ActivityGroup.tsx), never drawn again here
export function Legend() {
  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button variant="ghost" size="icon-xs" aria-label={t.open} title={t.open} className="size-[21px] text-muted-foreground">
          <HelpIcon />
        </Button>
      </PopoverTrigger>
      <PopoverContent
        aria-label={t.title}
        align="end"
        collisionPadding={8}
        className="flex max-h-[calc(100dvh-40px)] w-[min(304px,calc(100vw-16px))] flex-col gap-3 overflow-y-auto p-3 font-sans text-[11px]"
      >
        <Section title={t.header.title} first>
          <Item wide mark={<HeaderDot ok />}>{t.header.registry}</Item>
          <Item wide mark={<HeaderDot ok />}>{t.header.docker}</Item>
          <Item wide mark={<RunningCount running={3} total={6} />}>{t.header.running}</Item>
          <Item wide mark={<CrashedMark count={1} />}>{t.header.crashed}</Item>
          <Item wide mark={<EditIcon />}>{t.header.edit}</Item>
          <Item wide mark={<HelpIcon />}>{t.header.legend}</Item>
          <Item wide mark={<SearchKey />}>{t.header.search}</Item>
        </Section>
        <Section title={t.statuses}>
          {STATUSES.map((s) => <Item key={s.status} mark={<StatusDot status={s.status} aria-label={s.label} className="mt-[6px]" />}>{s.label}</Item>)}
          <Item mark={<StatusDot status="stopped" aria-hidden className="mt-[6px]" />}>{t.booking}</Item>
          <Item mark={<ToggleMark action="start" className="mt-[6px]" />}>{t.start}</Item>
          <Item mark={<ToggleMark action="stop" className="mt-[6px]" />}>{t.stop}</Item>
        </Section>
        <Section title={t.outsideRows}>
          <Item mark={<ForeignDot avoid={false} label={strings.foreign.process} />}>{t.foreignProcess}</Item>
          <Item mark={<ForeignDot avoid label={strings.foreign.avoid} />}>{t.avoidPort}</Item>
        </Section>
        <Section title={t.groups}>
          <li className="leading-[19px]"><b className="font-semibold text-status-foreign">{strings.foreign.outside}</b> — {t.outsideGroup}</li>
          <li className="leading-[19px]"><b className="font-normal text-muted-foreground">{strings.foreign.system}</b> — {t.systemGroup}</li>
          <li className="-mx-2 my-0.5">
            <ActivityGroup activity={{ project: '', id: 'legend', title: t.sampleActivity, opened: '2026-12-02', services: [] }}>{null}</ActivityGroup>
          </li>
          <li className="leading-[19px]">{t.activityGroup}</li>
        </Section>
        <Section title={t.strip}>
          {STRIP.map((state) => (
            <Item key={state} mark={<span className="mt-[6px] flex w-3"><StripCell state={state} /></span>}>{t.stripStates[state]}</Item>
          ))}
        </Section>
        <section className="flex flex-col gap-0.5">
          <div className="-mx-2 grid grid-cols-[1fr_auto_20px] items-start gap-1 px-2">
            <span className="leading-[19px]">{t.usage}</span>
            <Usage cpu={3.2} rss={187 * 1024 * 1024} />
            <span />
          </div>
        </section>
        <Section title={t.keys}>
          {t.keyList(SEARCH_KEY.label, OPEN_CLICK).map(([key, what]) => (
            <li key={key} className="grid grid-cols-[10ch_1fr] gap-2 leading-[19px]">
              <kbd className="justify-self-start rounded-sm border border-border px-[3px] font-mono text-[10px] leading-[15px]">{key}</kbd>
              <span>{what}</span>
            </li>
          ))}
          <li className="leading-[19px] text-muted-foreground">{t.keysNote}</li>
        </Section>
      </PopoverContent>
    </Popover>
  )
}
