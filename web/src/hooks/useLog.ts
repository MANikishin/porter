import { useEffect, useState } from 'react'

const MAX_LINES = 20_000

/** Скрытое окно не держит поток: колонка висит весь день, фоновая перерисовка лога съела бы ресурсы. */
export function useLog(key: string | undefined): { lines: string[]; stream: 'open' | 'closed' } {
  const [lines, setLines] = useState<string[]>([])
  const [visible, setVisible] = useState(document.visibilityState === 'visible')
  const [stream, setStream] = useState<'open' | 'closed'>('closed')

  useEffect(() => {
    const on = () => setVisible(document.visibilityState === 'visible')
    document.addEventListener('visibilitychange', on)
    return () => document.removeEventListener('visibilitychange', on)
  }, [])

  // Строки прежней службы не должны мелькать под новой, пока не пришёл её хвост.
  useEffect(() => setLines([]), [key])

  useEffect(() => {
    if (!key || !visible) {
      setStream('closed')
      return
    }
    // При возврате окна сервер присылает хвост из файла (reset) — пропущенное не теряется.
    const es = new EventSource(`/api/events?log=${encodeURIComponent(key)}`)
    es.addEventListener('open', () => setStream('open'))
    // CONNECTING после ошибки — штатный автоповтор EventSource; закрыт — повтора не будет.
    es.addEventListener('error', () => {
      if (es.readyState === EventSource.CLOSED) setStream('closed')
    })
    es.addEventListener('log', (e) => {
      const msg = JSON.parse((e as MessageEvent).data) as { lines: string[]; reset?: boolean }
      setLines((prev) => (msg.reset ? msg.lines : [...prev, ...msg.lines]).slice(-MAX_LINES))
    })
    return () => {
      es.close()
      setStream('closed')
    }
  }, [key, visible])

  return { lines, stream }
}
