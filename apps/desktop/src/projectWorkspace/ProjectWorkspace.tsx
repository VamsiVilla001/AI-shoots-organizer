import { lazy, Suspense, useEffect, useRef, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import * as api from '../api'
import { useUi } from '../store'
import { ThemeToggle } from '../components/ThemeToggle'
import { Icon } from '../components/Icon'
import { Wordmark } from '../components/Wordmark'
import { Processing } from './processing'
import { useProjects } from './model'
import { CommandPalette } from './commandPalette'
import { PageBoundary } from './pageBoundary'
import { Shortcuts } from './shortcuts'
import { contextKey, go, goHash, parseHash, type View } from '../route'
import { forgetMemory, useHash, useRoute, useScrollMemory } from '../routeHooks'
import './workspace.css'

// Loaded only when first opened.
const SettingsScreen = lazy(() => import('../screens/SettingsScreen').then(m => ({ default: m.SettingsScreen })))
const ProfileScreen = lazy(() => import('../screens/ProfileScreen').then(m => ({ default: m.ProfileScreen })))
const CataloguesScreen = lazy(() => import('../screens/CataloguesScreen').then(m => ({ default: m.CataloguesScreen })))
const AdminScreen = lazy(() => import('../screens/AdminScreen').then(m => ({ default: m.AdminScreen })))
const Collections = lazy(() => import('./nestedCollections').then(m => ({ default: m.Collections })))

const STEP_TITLES = { faces: 'Name faces', review: 'Review matches', groups: 'Groups', grouping: 'Manual grouping', people: 'Manage people', export: 'Export' }
function titleFor(view: View, folder: (id: number) => string | undefined, person: (id: number) => string | undefined): string {
  switch (view.name) {
    case 'stage': return { loaded: 'Loaded media', processing: 'Processing', processed: 'Processed' }[view.stage]
    case 'tag': return `${STEP_TITLES[view.step]} · ${folder(view.shootId) ?? 'Folder'}`
    case 'folder': return view.shootId === null ? 'All media' : folder(view.shootId) ?? 'Folder'
    case 'person': return person(view.personId) ?? 'Person'
    case 'tagged': return `${view.tag}: ${view.value}`
    case 'reference': return 'Reference people'
    case 'settings': return view.tab === 'catalogues' ? 'Catalogue exchange' : 'Settings'
    case 'admin': return 'Admin'
    case 'profile': return 'Profile'
    case 'collections': return 'Collections'
    case 'notFound': return 'Page not found'
  }
}

/** The views the Media Processing section draws. */
const inProcessing = (view: View) => ['stage', 'tag', 'folder', 'person', 'tagged', 'reference'].includes(view.name)

export function ProjectWorkspace({ accountId }: { accountId: string }) {
  const hash = useHash()
  const { view, query } = useRoute()
  const previewing = query.has('preview')
  // Where Media Processing was last, so leaving for Settings and coming back loses nothing.
  const processingHash = useRef('#/loaded')
  if (inProcessing(view)) processingHash.current = contextKey(hash)
  const processing = parseHash(processingHash.current)
  const [projectId, setProjectId] = useState<string | null>(null)
  const [publication, setPublication] = useState(0)
  const projectStore = useProjects(accountId)
  const progress = useUi(s => s.progress)
  const running = Object.values(progress).filter(p => p.jobsQueued + p.jobsRunning > 0).length
  const profile = useQuery({ queryKey: ['userProfile'], queryFn: api.getUserProfile })
  const session = useQuery({ queryKey: ['catalogueSession'], queryFn: api.catalogueSessionStatus })
  const isAdmin = session.data?.isAdmin === true
  const sections = [['general', 'General'], ['catalogues', 'Catalogue exchange']] as const
  const openProcessing = () => {
    // A second click on the current section goes to its first page.
    if (!inProcessing(view)) goHash(processingHash.current)
    else go({ name: 'stage', stage: view.name === 'reference' || view.name === 'stage' ? 'loaded' : 'processed' })
  }
  const toProcessing = () => goHash(processingHash.current)

  const [main, setMain] = useState<HTMLElement | null>(null)
  useScrollMemory(main, contextKey(hash))
  useEffect(() => { if (!window.location.hash) go({ name: 'stage', stage: 'loaded' }, { replace: true }) }, [])
  useEffect(() => forgetMemory, [])
  // Admin is the only page a signed-in member may not open.
  const refused = view.name === 'admin' && session.data !== undefined && !isAdmin
  useEffect(() => {
    if (!refused) return
    useUi.getState().pushNotice({ level: 'warn', message: 'Admin is for administrators.' })
    go({ name: 'stage', stage: 'loaded' }, { replace: true })
  }, [refused])

  // The window's name follows the page, and the keyboard follows it when what was clicked is gone.
  const shoots = useQuery({ queryKey: ['shoots'], queryFn: api.listShoots })
  const people = useQuery({ queryKey: ['people', null], queryFn: () => api.listPeople(null), enabled: view.name === 'person' })
  const title = titleFor(view, id => shoots.data?.find(shoot => shoot.id === id)?.name, id => people.data?.find(person => person.id === id)?.name)
  useEffect(() => { document.title = `${title} · SKWAD` }, [title])
  useEffect(() => { if (main && !previewing && document.activeElement === document.body) main.focus({ preventScroll: true }) }, [main, contextKey(hash).split('?')[0]])

  const [palette, setPalette] = useState(false)
  const [shortcuts, setShortcuts] = useState(false)
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault()
        if (!previewing && !document.querySelector('dialog[open]')) setPalette(open => !open)
      }
      const target = event.target as HTMLElement | null
      if (event.key === '?' && !target?.closest('input, textarea, select, [contenteditable]') && !document.querySelector('dialog[open], .pw-palette')) setShortcuts(true)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [previewing])

  // The last few records opened, offered first in search.
  const recentKey = `skwad.recent.${accountId}`
  const [recent, setRecent] = useState<string[]>(() => {
    try {
      return JSON.parse(localStorage.getItem(recentKey) ?? '[]') as string[]
    } catch {
      return []
    }
  })
  const place = contextKey(hash).split('?')[0]!
  useEffect(() => {
    if (!['tag', 'folder', 'person'].includes(view.name)) return
    setRecent(previous => {
      const next = [place, ...previous.filter(item => item !== place)].slice(0, 6)
      try {
        localStorage.setItem(recentKey, JSON.stringify(next))
      } catch {
        // Recent entries are a convenience only.
      }
      return next
    })
  }, [place])

  // The preview covers this; while it is open nothing here can be tabbed to or clicked.
  return <div className="pw-shell" {...(previewing ? { inert: '' } : {})}>
    <aside className="pw-sidebar">
      <Wordmark className="pw-brand" />
      <button type="button" className="pw-search-open" onClick={() => setPalette(true)}><span>Search…</span><kbd>Ctrl K</kbd></button>
      <nav aria-label="Main navigation">
        <button aria-current={inProcessing(view) ? 'page' : undefined} onClick={openProcessing}><span className="nav-label"><Icon name="processing" /><span>Media Processing</span></span>{running > 0 && <span className="badge count">{running}</span>}</button>
        {/* Administrators manage the team's accounts; members never see this. */}
        {isAdmin && <button aria-current={view.name === 'admin' ? 'page' : undefined} onClick={() => go({ name: 'admin' })}><span className="nav-label"><Icon name="admin" /><span>Admin</span></span></button>}
        <button aria-current={view.name === 'settings' ? 'page' : undefined} onClick={() => go({ name: 'settings', tab: 'general' })}><span className="nav-label"><Icon name="settings" /><span>Settings</span></span></button>
      </nav>
      <div className="pw-sidebar-bottom">
        <div className="pw-mode"><span>Appearance</span><ThemeToggle /></div>
        <button className="pw-profile" aria-current={view.name === 'profile' ? 'page' : undefined} onClick={() => go({ name: 'profile' })}><Icon name="profile" /><span className="pw-profile-text"><strong>{profile.data?.displayName || 'Your workspace'}</strong><span>{profile.data?.organisation || 'Local library'}</span></span></button>
      </div>
    </aside>
    <main className="pw-main" ref={setMain} tabIndex={-1}>
      {projectStore.error && <p role="alert" className="pw-error">{projectStore.error}</p>}
      {/* Kept mounted while other sections are open, so it comes back as it was. */}
      <div hidden={!inProcessing(view)}><PageBoundary resetKey={processingHash.current.split('?')[0]} onLeave={() => go({ name: 'stage', stage: 'processed' })}><Processing active={inProcessing(view)} view={processing.view} query={processing.query} projects={projectStore.projects} save={projectStore.save} onPublished={id => { setProjectId(id); setPublication(v => v + 1); go({ name: 'collections' }) }} /></PageBoundary></div>
      <PageBoundary key={view.name} onLeave={() => go({ name: 'stage', stage: 'processed' })}><Suspense fallback={<p role="status" className="pw-loading">Loading…</p>}>
        {view.name === 'collections' && <Collections key={publication} projects={projectStore.projects} save={projectStore.save} replaceMembers={projectStore.replaceMembers} loading={projectStore.loading} saving={projectStore.saving} projectId={projectId} setProjectId={setProjectId} onProcess={toProcessing} />}
        {view.name === 'admin' && isAdmin && <div className="pw-existing"><AdminScreen /></div>}
        {view.name === 'settings' && <><header className="pw-heading"><div><span className="pw-eyebrow">Workspace</span><h1>Settings</h1><p>Make SKWAD work for you.</p></div></header>
          <div className="pw-tabs" aria-label="Settings sections">{sections.map(([id, label]) => <button key={id} aria-pressed={view.tab === id} onClick={() => go({ name: 'settings', tab: id })}>{label}</button>)}</div>
          <div className="pw-existing pw-settings">{view.tab === 'catalogues' ? <CataloguesScreen /> : <SettingsScreen />}</div>
        </>}
        {view.name === 'profile' && <div className="pw-existing pw-profile-screen"><ProfileScreen /></div>}
      </Suspense></PageBoundary>
      {view.name === 'notFound' && <div className="empty-state pw-empty"><h2>That page does not exist</h2><p>The address {view.path} does not match anything in SKWAD.</p><button className="primary" onClick={toProcessing}>Go to Media Processing</button></div>}
    </main>
    {palette && <CommandPalette isAdmin={isAdmin} recent={recent} onClose={() => setPalette(false)} onShortcuts={() => setShortcuts(true)} />}
    {shortcuts && <Shortcuts onClose={() => setShortcuts(false)} />}
  </div>
}
