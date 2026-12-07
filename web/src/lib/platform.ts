// The platform, read in one place (author, 2026-12-05): the search key is ⌘K on macOS and Ctrl K elsewhere, in the
// header's label, the legend, aria-keyshortcuts and the key handler alike. DOM-free: the navigator is passed in, so
// the root unit tests read it (tests/web/platform.test.ts)

type Nav = { platform?: string; userAgentData?: { platform?: string } }

/** macOS (and iPadOS with a keyboard): userAgentData.platform where the browser has it (Chromium), else the older
 * navigator.platform (Safari, Firefox). */
export function isMac(nav: Nav = navigator as Nav): boolean {
  const platform = nav.userAgentData?.platform ?? nav.platform ?? ''
  return /mac|iphone|ipad|ipod/i.test(platform)
}

/** The search key in words and for aria-keyshortcuts. */
export const searchKey = (mac: boolean) => (mac ? { label: '⌘K', aria: 'Meta+K' } : { label: 'Ctrl K', aria: 'Control+K' })

/** ⌘K on macOS, Ctrl+K elsewhere, by the key's place (e.code), so any keyboard layout works; no other modifier. */
export function isSearchKey(e: Pick<KeyboardEvent, 'code' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>, mac: boolean): boolean {
  if (e.code !== 'KeyK' || e.altKey || e.shiftKey) return false
  return mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey
}

/** The click that opens a running service in a new tab: ⌘-click on macOS, where Ctrl-click is the context menu;
 * Ctrl-click on Windows and Linux. */
export const openClick = (mac: boolean) => (mac ? '⌘-click' : 'Ctrl-click')
export const isOpenClick = (e: Pick<MouseEvent, 'metaKey' | 'ctrlKey'>, mac: boolean) => (mac ? e.metaKey : e.ctrlKey)

/** This browser's platform, search key and open click, read once. */
export const MAC = typeof navigator === 'undefined' ? true : isMac()
export const OPEN_CLICK = openClick(MAC)

/** This browser's search key, read once. */
export const SEARCH_KEY = searchKey(MAC)
