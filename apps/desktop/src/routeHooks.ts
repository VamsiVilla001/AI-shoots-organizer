import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { currentHash, parseHash, setQuery, setRouteGuard, subscribeRoute } from './route'

export function useHash() {
  return useSyncExternalStore(subscribeRoute, currentHash)
}

export function useRoute() {
  const hash = useHash()
  return useMemo(() => parseHash(hash), [hash])
}

const read = (key: string, fallback: string) => parseHash(currentHash()).query.get(key) ?? fallback
const samePage = (a: string, b: string) => a.split('?')[0] === b.split('?')[0]

/**
 * A search, filter or page number that lives in the address. A component keeps its value while
 * another page is on screen, and picks up a new one when its own page is opened with it.
 */
export function useQueryState<T extends string = string>(key: string, fallback: NoInfer<T>) {
  const own = useRef(currentHash())
  const [value, setValue] = useState<T>(() => read(key, fallback) as T)
  useEffect(() => subscribeRoute(() => {
    if (samePage(currentHash(), own.current)) setValue(read(key, fallback) as T)
  }), [key, fallback])
  const set = (next: T) => {
    setValue(next)
    if (samePage(currentHash(), own.current)) setQuery({ [key]: next === fallback ? null : next })
  }
  return [value, set] as const
}

/** A display choice that outlives the session, such as List or Tiles. */
export function usePreference<T extends string = string>(key: string, fallback: NoInfer<T>) {
  const [value, setValue] = useState<T>(() => {
    try {
      return (localStorage.getItem(`skwad.${key}`) as T | null) ?? fallback
    } catch {
      return fallback
    }
  })
  const set = (next: T) => {
    setValue(next)
    try {
      localStorage.setItem(`skwad.${key}`, next)
    } catch {
      // Still applies for this session.
    }
  }
  return [value, set] as const
}

/** Asks before edits that have not been saved are left behind. */
export function useUnsavedGuard(dirty: boolean) {
  useEffect(() => {
    if (!dirty) return
    setRouteGuard(() => 'You have changes that are not saved. Leave without saving them?')
    return () => setRouteGuard(null)
  }, [dirty])
}

const memory = new Map<string, unknown>()
export const forgetMemory = () => memory.clear()

/** State that returns when the same thing is shown again: a selection, a half-typed name. */
export function useRemembered<T>(key: string, fallback: T) {
  const [value, setValue] = useState<T>(() => (memory.has(key) ? (memory.get(key) as T) : fallback))
  useEffect(() => { memory.set(key, value) }, [key, value])
  return [value, setValue] as const
}

/** Puts each page back where it was scrolled to, once its content is tall enough again. */
export function useScrollMemory(element: HTMLElement | null, key: string) {
  const positions = useRef(new Map<string, number>())
  const current = useRef(key)
  const restoring = useRef(false)
  if (current.current !== key) {
    current.current = key
    restoring.current = true
  }
  useEffect(() => {
    if (!element) return
    const save = () => { if (!restoring.current) positions.current.set(current.current, element.scrollTop) }
    element.addEventListener('scroll', save, { passive: true })
    return () => element.removeEventListener('scroll', save)
  }, [element])
  useEffect(() => {
    if (!element) return
    const target = positions.current.get(key) ?? 0
    const started = Date.now()
    let timer = 0
    const stop = () => { restoring.current = false; window.clearTimeout(timer) }
    const attempt = () => {
      element.scrollTop = target
      // Lists arrive after the page does; try again briefly, and give way to the user at once.
      if (Math.abs(element.scrollTop - target) < 2 || Date.now() - started > 2000) stop()
      else timer = window.setTimeout(attempt, 60)
    }
    timer = window.setTimeout(attempt, 0)
    element.addEventListener('wheel', stop, { once: true, passive: true })
    element.addEventListener('pointerdown', stop, { once: true })
    return () => { window.clearTimeout(timer); element.removeEventListener('wheel', stop); element.removeEventListener('pointerdown', stop) }
  }, [element, key])
}
