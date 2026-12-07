import { describe, expect, it } from 'vitest'
import { isMac, isOpenClick, isSearchKey, openClick, searchKey } from '../../web/src/lib/platform.ts'

// The search key (author, 2026-12-05): ⌘K on macOS, Ctrl K elsewhere, in the label, the legend, aria-keyshortcuts
// and the handler. The platform comes from one place: userAgentData.platform where the browser has it, else platform
const nav = (platform: string, uaPlatform?: string) => ({ platform, userAgentData: uaPlatform === undefined ? undefined : { platform: uaPlatform } })
const key = (over: Partial<KeyboardEvent>) => ({ code: 'KeyK', metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...over })

describe('platform', () => {
  it('macOS by userAgentData first, then by navigator.platform', () => {
    expect(isMac(nav('MacIntel'))).toBe(true)
    expect(isMac(nav('iPad'))).toBe(true)
    expect(isMac(nav('Win32'))).toBe(false)
    expect(isMac(nav('Linux x86_64'))).toBe(false)
    expect(isMac(nav('MacIntel', 'Windows'))).toBe(false)
    expect(isMac(nav('Win32', 'macOS'))).toBe(true)
    expect(isMac(nav('Win32', ''))).toBe(false)
  })
  it('the label and the shortcut for assistive technology', () => {
    expect(searchKey(true)).toEqual({ label: '⌘K', aria: 'Meta+K' })
    expect(searchKey(false)).toEqual({ label: 'Ctrl K', aria: 'Control+K' })
  })
  it('⌘K on macOS, Ctrl+K elsewhere, by the key\'s place (any layout), without other modifiers', () => {
    expect(isSearchKey(key({ metaKey: true }), true)).toBe(true)
    expect(isSearchKey(key({ ctrlKey: true }), true)).toBe(false)
    expect(isSearchKey(key({ ctrlKey: true }), false)).toBe(true)
    expect(isSearchKey(key({ metaKey: true }), false)).toBe(false)
    expect(isSearchKey(key({ ctrlKey: true, altKey: true }), false)).toBe(false)
    expect(isSearchKey(key({ ctrlKey: true, shiftKey: true }), false)).toBe(false)
    expect(isSearchKey(key({ code: 'KeyL', ctrlKey: true }), false)).toBe(false)
  })
  it('a click that opens a running service in a new tab: ⌘ on macOS (Ctrl-click there is the context menu), Ctrl elsewhere', () => {
    expect(openClick(true)).toBe('⌘-click')
    expect(openClick(false)).toBe('Ctrl-click')
    expect(isOpenClick({ metaKey: true, ctrlKey: false }, true)).toBe(true)
    expect(isOpenClick({ metaKey: false, ctrlKey: true }, true)).toBe(false)
    expect(isOpenClick({ metaKey: false, ctrlKey: true }, false)).toBe(true)
    expect(isOpenClick({ metaKey: true, ctrlKey: false }, false)).toBe(false)
  })
})
