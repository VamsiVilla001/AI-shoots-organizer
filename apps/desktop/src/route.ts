/**
 * Where the user is, held in the URL hash and nowhere else. `#/processed/12/groups?person=5`
 * is a folder's Groups step; reload, Back, Forward and a copied address all return to it.
 *
 * The parsing half is pure (tests/route.test.ts). The history half touches `window`.
 */

export type Stage = 'loaded' | 'processing' | 'processed'
export type TagStep = 'faces' | 'review' | 'groups' | 'grouping' | 'people' | 'export'
export type SettingsTab = 'general' | 'catalogues'

export type View =
  | { name: 'stage'; stage: Stage }
  /** A processed folder being named, grouped or exported. */
  | { name: 'tag'; shootId: number; step: TagStep }
  /** A folder's files; `null` is every folder together. */
  | { name: 'folder'; shootId: number | null }
  /** One person's files, across folders. */
  | { name: 'person'; personId: number }
  /** Everything carrying one taxonomy value. */
  | { name: 'tagged'; tag: string; value: string }
  | { name: 'reference'; personId: number | null }
  | { name: 'settings'; tab: SettingsTab }
  | { name: 'admin' }
  | { name: 'profile' }
  | { name: 'collections' }
  | { name: 'notFound'; path: string }

export interface Route {
  view: View
  query: URLSearchParams
}

const STAGES: readonly string[] = ['loaded', 'processing', 'processed']
const STEPS: readonly string[] = ['faces', 'review', 'groups', 'grouping', 'people', 'export']

function id(text: string | undefined): number | null {
  return text && /^[1-9]\d*$/.test(text) ? Number(text) : null
}

function decode(text: string): string {
  try {
    return decodeURIComponent(text)
  } catch {
    return text
  }
}

function viewFor(parts: string[], path: string): View {
  const [head, second, third] = parts
  const missing: View = { name: 'notFound', path }
  if (head === undefined) return { name: 'stage', stage: 'loaded' }
  if (head === 'processed' && second !== undefined) {
    const shootId = id(second)
    const step = third ?? 'faces'
    return shootId !== null && STEPS.includes(step) && parts.length <= 3 ? { name: 'tag', shootId, step: step as TagStep } : missing
  }
  if (head === 'tagged') return parts.length === 3 ? { name: 'tagged', tag: decode(second!), value: decode(third!) } : missing
  if (parts.length > 2) return missing
  if (STAGES.includes(head)) return second === undefined ? { name: 'stage', stage: head as Stage } : missing
  if (head === 'media') return second === undefined ? { name: 'folder', shootId: null } : missing
  if (head === 'folder') return id(second) === null ? missing : { name: 'folder', shootId: id(second) }
  if (head === 'people') return id(second) === null ? missing : { name: 'person', personId: id(second)! }
  if (head === 'reference') {
    if (second === undefined) return { name: 'reference', personId: null }
    return id(second) === null ? missing : { name: 'reference', personId: id(second) }
  }
  if (head === 'settings') {
    if (second === undefined) return { name: 'settings', tab: 'general' }
    return second === 'catalogues' ? { name: 'settings', tab: 'catalogues' } : missing
  }
  if (second !== undefined) return missing
  if (head === 'admin') return { name: 'admin' }
  if (head === 'profile') return { name: 'profile' }
  if (head === 'collections') return { name: 'collections' }
  return missing
}

export function parseHash(hash: string): Route {
  const text = hash.replace(/^#/, '')
  const mark = text.indexOf('?')
  const path = mark < 0 ? text : text.slice(0, mark)
  return {
    view: viewFor(path.split('/').filter(Boolean), path),
    query: new URLSearchParams(mark < 0 ? '' : text.slice(mark + 1)),
  }
}

function pathFor(view: View): string {
  switch (view.name) {
    case 'stage': return `/${view.stage}`
    case 'tag': return view.step === 'faces' ? `/processed/${view.shootId}` : `/processed/${view.shootId}/${view.step}`
    case 'folder': return view.shootId === null ? '/media' : `/folder/${view.shootId}`
    case 'person': return `/people/${view.personId}`
    case 'tagged': return `/tagged/${encodeURIComponent(view.tag)}/${encodeURIComponent(view.value)}`
    case 'reference': return view.personId === null ? '/reference' : `/reference/${view.personId}`
    case 'settings': return view.tab === 'general' ? '/settings' : `/settings/${view.tab}`
    case 'notFound': return view.path
    default: return `/${view.name}`
  }
}

export function formatHash(view: View, query?: Record<string, string> | URLSearchParams): string {
  const text = new URLSearchParams(query).toString()
  return `#${pathFor(view)}${text ? `?${text}` : ''}`
}

/** The address without the preview overlay: what scroll and selection are remembered under. */
export function contextKey(hash: string): string {
  const { view, query } = parseHash(hash)
  query.delete('preview')
  return formatHash(view, query)
}

// ---- history --------------------------------------------------------------

const listeners = new Set<() => void>()
/** Asked before leaving; returns the question to put, or null when nothing would be lost. */
let guard: (() => string | null) | null = null
/** How that question is put. The app gives its own dialog; without one the browser's is used. */
let ask = async (question: string): Promise<boolean> => window.confirm(question)
export function setRouteAsker(next: (question: string) => Promise<boolean>) {
  ask = next
}
let shown = typeof window === 'undefined' ? '' : window.location.hash

export const currentHash = () => window.location.hash

export function subscribeRoute(listener: () => void) {
  listeners.add(listener)
  return () => { listeners.delete(listener) }
}

function emit() {
  shown = window.location.hash
  closing = false
  listeners.forEach((listener) => listener())
}

/**
 * Leaving the page part of the address (not just a filter or the preview). When something would be
 * lost the answer is no for now, and `proceed` runs if the person says to leave anyway.
 */
function mayLeave(next: string, proceed: () => void): boolean {
  const question = guard?.() ?? null
  if (question === null || pathFor(parseHash(next).view) === pathFor(parseHash(shown).view)) return true
  void ask(question).then((leave) => {
    if (!leave) return
    guard = null
    proceed()
  })
  return false
}

export function goHash(hash: string, options: { replace?: boolean; state?: unknown } = {}) {
  if (hash === window.location.hash || !mayLeave(hash, () => goHash(hash, options))) return
  if (options.replace) window.history.replaceState(options.state ?? window.history.state, '', hash)
  else window.history.pushState(options.state ?? null, '', hash)
  emit()
}

export function go(view: View, options: { query?: Record<string, string>; replace?: boolean } = {}) {
  goHash(formatHash(view, options.query), { replace: options.replace })
}

/** Sets or (with `null` or '') removes query values without adding a history entry. */
export function setQuery(values: Record<string, string | null>) {
  const { view, query } = parseHash(window.location.hash)
  for (const [key, value] of Object.entries(values)) {
    if (value === null || value === '') query.delete(key)
    else query.set(key, value)
  }
  goHash(formatHash(view, query), { replace: true })
}

// The preview overlay is an entry of its own, so Back closes it.

export function openPreview(mediaId: number) {
  const { view, query } = parseHash(window.location.hash)
  const already = query.has('preview')
  query.set('preview', String(mediaId))
  goHash(formatHash(view, query), already ? { replace: true } : { state: { preview: true } })
}

/** Set while Back is on its way, so a second Escape does not step back twice. */
let closing = false

export function closePreview() {
  const { view, query } = parseHash(window.location.hash)
  if (!query.has('preview') || closing) return
  // Opened from this page: step back to it. Opened from a shared address or a reload: just drop it.
  if ((window.history.state as { preview?: boolean } | null)?.preview) {
    closing = true
    window.history.back()
    return
  }
  query.delete('preview')
  goHash(formatHash(view, query), { replace: true, state: {} })
}

export function setRouteGuard(next: (() => string | null) | null) {
  guard = next
}

if (typeof window !== 'undefined') {
  // Back, Forward, and an address typed by hand.
  const arrived = () => {
    if (window.location.hash === shown) return
    const wanted = window.location.hash
    if (!mayLeave(wanted, () => goHash(wanted))) {
      window.history.pushState(null, '', shown)
      return
    }
    emit()
  }
  window.addEventListener('popstate', arrived)
  window.addEventListener('hashchange', arrived)
  window.addEventListener('beforeunload', (event) => {
    if (guard?.()) event.preventDefault()
  })
}
