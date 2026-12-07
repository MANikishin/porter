import Anser from 'anser'
import { useVirtualizer } from '@tanstack/react-virtual'
import { X } from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { useLog } from '@/hooks/useLog'
import { strings } from '@/lib/strings'

export function LogPanel({ logKey, filterRef, onClose }: {
  logKey: string
  filterRef: React.RefObject<HTMLInputElement | null>
  onClose: () => void
}) {
  const { lines, stream } = useLog(logKey)
  const [filter, setFilter] = useState('')
  const shown = useMemo(() => (filter ? lines.filter((l) => l.toLowerCase().includes(filter.toLowerCase())) : lines), [lines, filter])
  const box = useRef<HTMLDivElement>(null)
  const v = useVirtualizer({ count: shown.length, getScrollElement: () => box.current, estimateSize: () => 14, overscan: 30 })
  // Хвост догоняем, только пока читатель внизу: прокрутил вверх — болтливая служба не утаскивает его обратно.
  const atBottom = useRef(true)
  useEffect(() => {
    atBottom.current = true
  }, [logKey])
  useEffect(() => {
    if (atBottom.current && shown.length) v.scrollToIndex(shown.length - 1, { align: 'end' })
  }, [shown, v])
  const onScroll = () => {
    const el = box.current
    if (el) atBottom.current = el.scrollTop + el.clientHeight >= el.scrollHeight - 2
  }
  return (
    <section data-testid="log" data-stream={stream} className="flex h-full flex-col bg-log-bg text-log-fg">
      <div className="flex h-[22px] shrink-0 items-center gap-2 border-b border-log-border px-2 text-[10.5px]">
        <b className="truncate">{logKey}</b>
        <Input
          ref={filterRef}
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          placeholder={strings.log.filter}
          aria-label={strings.log.filterLabel}
          className="ml-auto h-4 w-24 rounded-none border-x-0 border-t-0 border-b border-transparent bg-transparent px-0 py-0 text-right font-mono text-[10.5px] text-inherit placeholder:text-log-muted focus-visible:border-log-muted focus-visible:outline-none md:text-[10.5px]"
        />
        <Button
          variant="ghost"
          size="icon-xs"
          aria-label={strings.log.close}
          onClick={onClose}
          className="size-4 text-log-muted hover:bg-log-border hover:text-log-fg"
        >
          <X className="size-3" />
        </Button>
      </div>
      <div ref={box} data-testid="log-lines" onScroll={onScroll} className="flex-1 overflow-auto px-2 py-1 text-[10px] leading-[14px]">
        <div style={{ height: v.getTotalSize(), position: 'relative' }}>
          {v.getVirtualItems().map((item) => (
            <div
              key={item.key}
              style={{ position: 'absolute', top: item.start, left: 0, right: 0 }}
              className="whitespace-pre"
              // anser превращает ANSI-цвета dev-серверов в span; escapeForHtml — защита от разметки в логе
              dangerouslySetInnerHTML={{ __html: Anser.ansiToHtml(Anser.escapeForHtml(shown[item.index])) }}
            />
          ))}
        </div>
      </div>
    </section>
  )
}
