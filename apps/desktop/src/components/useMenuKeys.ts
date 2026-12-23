import { useEffect, useRef } from 'react'

/**
 * Keyboard behaviour for the right-click menus: the first item is focused, arrows move, Escape
 * closes only the menu, and focus returns to where it was.
 */
export function useMenuKeys<T extends HTMLElement>(onClose: () => void) {
  const menu = useRef<T>(null)
  const close = useRef(onClose)
  close.current = onClose
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null
    const items = () => [...(menu.current?.querySelectorAll<HTMLElement>('button:not(:disabled)') ?? [])]
    items()[0]?.focus()
    const onKey = (event: KeyboardEvent) => {
      // The menu gave way to a dialog, which has its own keys.
      if (!menu.current) return
      if (event.key === 'Escape' || event.key === 'Tab') {
        event.preventDefault()
        event.stopPropagation()
        close.current()
        return
      }
      const list = items()
      const at = list.indexOf(document.activeElement as HTMLElement)
      const next = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: list.length - 1 }[event.key]
      if (next === undefined || list.length === 0) return
      event.preventDefault()
      event.stopPropagation()
      list[(next + list.length) % list.length]!.focus()
    }
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('keydown', onKey)
      if (document.activeElement === document.body || menu.current?.contains(document.activeElement)) before?.focus()
    }
  }, [])
  return menu
}
