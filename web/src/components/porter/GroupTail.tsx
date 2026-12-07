import { strings } from '@/lib/strings'
import { Usage } from './Usage'

// Правая часть заголовка любой группы: ячейка порта блока и счётчик «запущено/всего».
// Ширины фиксированы по самым широким вариантам (порт — 5 цифр, счётчик — «100/100»: в «системном» бывает больше 99),
// поэтому счётчики стоят одной колонкой во всех заголовках, как бы ни менялись цифры
// Then the group's CPU and RAM (a project's sum; empty for the other groups) and the empty 20 px of the rows'
// button column, so the usage cells stand exactly over the rows' ones
export function GroupTail({ port, running, total, cpu, rss }: { port?: number; running: number; total: number; cpu?: number; rss?: number }) {
  return (
    <>
      {/* A group without a block port gives that cell to its title: the cells right of it keep their x, since every
          width here is fixed and the run is pushed to the right edge (a caps title such as OUTSIDE THE REGISTRY needs it) */}
      <span data-testid="group-port" className={port === undefined ? 'ml-auto' : 'cap-line ml-auto w-[5ch] shrink-0 text-right font-mono text-[10px] font-normal text-muted-foreground'}>
        {port}
      </span>
      <span data-testid="group-count" title={strings.groupCount(running, total)} className="cap-line w-[7ch] shrink-0 text-right font-mono text-[10px] font-normal tabular-nums">
        {running}/{total}
      </span>
      <span className="flex shrink-0 gap-1">
        <Usage cpu={cpu} rss={rss} />
        <span aria-hidden className="w-5" />
      </span>
    </>
  )
}
