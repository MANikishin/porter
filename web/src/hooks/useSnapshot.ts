import { useEffect, useState } from 'react'
import { normalize, type RawSnapshot, type Snapshot } from '@/lib/snapshot'

const RETRY_MS = 3000

/** online — поток снимков открыт; без него снимок устарел и действия не отправляются. */
export function useSnapshot(): { snap: Snapshot | undefined; online: boolean } {
  const [snap, setSnap] = useState<Snapshot>()
  const [online, setOnline] = useState(true)
  useEffect(() => {
    let es: EventSource
    let retry: ReturnType<typeof setTimeout> | undefined
    const connect = () => {
      es = new EventSource('/api/events')
      es.addEventListener('open', () => setOnline(true))
      es.addEventListener('snapshot', (e) => setSnap(normalize(JSON.parse((e as MessageEvent).data) as RawSnapshot)))
      es.addEventListener('error', () => {
        setOnline(false)
        // CONNECTING — EventSource повторит сам; закрыт (ответ не 200) — сам не повторит, переподключаемся мы.
        if (es.readyState === EventSource.CLOSED) retry = setTimeout(connect, RETRY_MS)
      })
    }
    connect()
    return () => {
      clearTimeout(retry)
      es.close()
    }
  }, [])
  useEffect(() => {
    // Badging API: число упавших на иконке porter в Dock (только у установленного PWA).
    const nav = navigator as Navigator & { setAppBadge?: (n: number) => Promise<void>; clearAppBadge?: () => Promise<void> }
    if (!snap || !nav.setAppBadge) return
    // Отказ (нет разрешения, окно не PWA) не важен: бейдж — подсказка, не данные.
    void (snap.crashed ? nav.setAppBadge(snap.crashed) : nav.clearAppBadge?.())?.catch(() => {})
  }, [snap?.crashed])
  return { snap, online }
}
