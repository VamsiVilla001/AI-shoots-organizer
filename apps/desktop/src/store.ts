/**
 * UI state that is not server data: navigation, the active shoot, live
 * progress pushed from the backend, and transient notices. Server data itself
 * lives in TanStack Query.
 */

import { create } from 'zustand'
import type { ExportProgressEvent, Media, NoticeEvent, ProgressEvent, ShareLoginEvent } from '@skwad/shared-types'
import { closePreview, currentHash, go, openPreview, parseHash } from './route'

export type Screen = 'shoots' | 'groups' | 'players' | 'albums' | 'review' | 'export' | 'catalogues' | 'profile' | 'admin' | 'settings'

/** A notice may carry the address of what it is about. */
export type LocalNotice = NoticeEvent & { to?: string }

export interface Notice extends LocalNotice {
  id: number
}

export type Theme = 'light' | 'dark'

const THEME_STORAGE_KEY = 'skwad.theme'

/** Respects an explicit choice; otherwise follows the OS preference at startup. */
function initialTheme(): Theme {
  try {
    const stored = localStorage.getItem(THEME_STORAGE_KEY)
    if (stored === 'light' || stored === 'dark') return stored
  } catch {
    // Browser storage unavailable — fall through to the system preference.
  }
  return window.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'
}

/**
 * What Cut/Copy is holding, waiting for a Paste onto a collection.
 *
 * Media carries the whole rows rather than ids because a paste has to know
 * each file's shoot to find (or create) the right group inside the target
 * collection. `source` is the group the files were cut *from* — null when
 * they were copied from the library at large, where there is nothing to cut
 * them out of.
 */
export type WorkspaceClipboard =
  | { kind: 'media'; mode: 'cut' | 'copy'; media: Media[]; source: { shootId: number; groupId: number } | null }
  | { kind: 'collection'; mode: 'cut' | 'copy'; projectId: string; collectionId: string; name: string }

/**
 * A collection export running in the background. It lives here rather than in
 * the dialog that started it so the dialog can close and the copy keeps going
 * with only the corner progress card on screen.
 */
export interface CollectionExportJob {
  shootId: number
  collectionName: string
  destination: string
  /** The export record the backend reports progress against: one job for
   *  every shoot the collection draws from. */
  exportId: number
  /** Disable Stop while the server processes the request. */
  stopping: boolean
}

interface UiState {
  screen: Screen
  /** Applied to <html data-theme> by App. */
  theme: Theme
  /** The shoot the workspace screens operate on. */
  activeShootId: number | null
  /** Latest progress per shoot, pushed by the backend monitor. */
  progress: Record<number, ProgressEvent>
  exportProgress: ExportProgressEvent | null
  /** The background collection export, if one is running. */
  collectionExport: CollectionExportJob | null
  /** What Cut/Copy is holding, if anything. */
  clipboard: WorkspaceClipboard | null
  /**
   * The tag a collection is being built from, so the dialog can name the
   * collection after it and put the tag on the collection once it exists.
   */
  pendingCollectionTag: { tag: string | null; value: string } | null
  /** Person ids handed from Albums to the Export screen; null means no filter. */
  exportPersonIds: number[] | null
  notices: Notice[]
  /** Open videos on analysed sample frames instead of loading the original stream. */
  viewerPreferVideoFaces: boolean
  viewerIds: number[]
  /** A NAS share the server needs a login for, and the shoots waiting on it. */
  shareLogin: { host: string; share: string; shootIds: number[] } | null
  /** Shares whose login popup was put off; asked again after a reload. */
  sharesPutOff: string[]

  toggleTheme: () => void
  navigate: (screen: Screen) => void
  openExport: (personIds: number[]) => void
  setProgress: (event: ProgressEvent) => void
  setExportProgress: (event: ExportProgressEvent | null) => void
  setCollectionExport: (job: CollectionExportJob | null) => void
  setClipboard: (clipboard: WorkspaceClipboard | null) => void
  setPendingCollectionTag: (pending: { tag: string | null; value: string } | null) => void
  pushNotice: (notice: LocalNotice) => void
  dismissNotice: (id: number) => void
  askShareLogin: (event: ShareLoginEvent) => void
  /** Closes the popup; `putOff` keeps it from coming back for that share. */
  closeShareLogin: (putOff: boolean) => void
  /** Another person connected this share: close its popup if it is open. */
  shareConnected: (event: ShareLoginEvent) => void
  /** `ids` is the list on screen, so the viewer can step through it. */
  openViewer: (mediaId: number, preferVideoFaces?: boolean, ids?: number[]) => void
  closeViewer: () => void
  resetWorkspace: () => void
}

/** Where on screen the clicked thumbnail was, so the picture can grow out of it. Read once. */
let viewerOrigin: DOMRect | null = null
export function takeViewerOrigin() {
  const origin = viewerOrigin
  viewerOrigin = null
  return origin
}

let noticeCounter = 0

/** What opened the preview, so closing it puts the keyboard back there. */
let viewerOpener: HTMLElement | null = null
export function returnViewerFocus() {
  // Stepping to the next photo also ends one viewer and starts another.
  if (parseHash(currentHash()).query.has('preview')) return
  // The whole window went full screen, so that stepping between photos keeps it; closing ends it.
  if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
  if (viewerOpener?.isConnected) viewerOpener.focus()
  else document.querySelector<HTMLElement>('.pw-main')?.focus()
  viewerOpener = null
}

const shareKey = (share: { host: string; share: string }) => `${share.host}\\${share.share}`.toLowerCase()

export const useUi = create<UiState>((set, get) => ({
  screen: 'shoots',
  theme: initialTheme(),
  activeShootId: null,
  progress: {},
  exportProgress: null,
  collectionExport: null,
  clipboard: null,
  pendingCollectionTag: null,
  exportPersonIds: null,
  notices: [],
  viewerPreferVideoFaces: false,
  shareLogin: null,
  sharesPutOff: [],

  toggleTheme: () =>
    set((state) => {
      const next: Theme = state.theme === 'dark' ? 'light' : 'dark'
      try {
        localStorage.setItem(THEME_STORAGE_KEY, next)
      } catch {
        // The toggle still works for this session without browser storage.
      }
      return { theme: next }
    }),

  // The sorting screens ask to move by screen name; the address is what moves.
  navigate: (screen) => {
    const shootId = get().activeShootId
    if (shootId === null) return
    if (screen === 'export') go({ name: 'tag', shootId, step: 'export' })
    else if (screen === 'groups') go({ name: 'tag', shootId, step: 'grouping' })
  },

  openExport: (personIds) => {
    const shootId = get().activeShootId
    if (shootId !== null) go({ name: 'tag', shootId, step: 'export' }, { query: { people: personIds.join(',') } })
  },

  setProgress: (event) =>
    set((state) => ({ progress: { ...state.progress, [event.shootId]: event } })),

  setExportProgress: (event) => set({ exportProgress: event }),
  setCollectionExport: (job) => set({ collectionExport: job }),
  setClipboard: (clipboard) => set({ clipboard }),
  setPendingCollectionTag: (pendingCollectionTag) => set({ pendingCollectionTag }),

  pushNotice: (notice) =>
    set((state) => {
      const entry: Notice = { ...notice, id: ++noticeCounter }
      // Auto-dismiss everything except errors, which stay until closed.
      if (notice.level !== 'error') {
        setTimeout(() => useUi.getState().dismissNotice(entry.id), 5000)
      }
      // Keep the stack shallow; old news is not worth scrolling.
      return { notices: [...state.notices.slice(-4), entry] }
    }),

  dismissNotice: (id) => set((state) => ({ notices: state.notices.filter((n) => n.id !== id) })),

  askShareLogin: (event) =>
    set((state) => {
      const key = shareKey(event)
      if (state.sharesPutOff.includes(key)) return {}
      const open = state.shareLogin && shareKey(state.shareLogin) === key ? state.shareLogin : null
      // One popup at a time; a second share waits for its next failure.
      if (state.shareLogin && !open) return {}
      const shootIds = [...(open?.shootIds ?? [])]
      if (event.shootId !== null && !shootIds.includes(event.shootId)) shootIds.push(event.shootId)
      return { shareLogin: { host: event.host, share: event.share, shootIds } }
    }),

  closeShareLogin: (putOff) =>
    set((state) => ({
      shareLogin: null,
      sharesPutOff: putOff && state.shareLogin ? [...state.sharesPutOff, shareKey(state.shareLogin)] : state.sharesPutOff,
    })),

  shareConnected: (event) =>
    set((state) => ({
      shareLogin: state.shareLogin && shareKey(state.shareLogin) === shareKey(event) ? null : state.shareLogin,
      sharesPutOff: state.sharesPutOff.filter((key) => key !== shareKey(event)),
    })),

  viewerIds: [],
  openViewer: (mediaId, preferVideoFaces = false, ids = []) => {
    if (!parseHash(currentHash()).query.has('preview')) {
      viewerOpener = document.activeElement as HTMLElement | null
      viewerOrigin = viewerOpener?.querySelector('img')?.getBoundingClientRect() ?? null
    }
    set({ viewerPreferVideoFaces: preferVideoFaces, viewerIds: ids })
    openPreview(mediaId)
  },
  closeViewer: closePreview,
  resetWorkspace: () =>
    set({
      screen: 'shoots',
      activeShootId: null,
      progress: {},
      exportProgress: null,
      collectionExport: null,
      exportPersonIds: null,
      viewerPreferVideoFaces: false,
    }),
}))
