import { confirmAction } from '../components/ConfirmHost'
import { lazy, Suspense, useEffect, useLayoutEffect, useRef, useState, type MouseEvent, type ReactNode } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { needsCheck } from '../secondOpinion'
import { pickFolder } from '../pickers'
import { isTauri } from '../transport'
import { CardImport } from './cardImport'
import type { Media, ShootSummary } from '@skwad/shared-types'
import * as api from '../api'
import { thumbUrl } from '../media'
import { useUi } from '../store'
import { useMenuKeys } from '../components/useMenuKeys'
import { ProgressPanel } from '../components/ProgressPanel'
import { Icon } from '../components/Icon'
import { MenuButton } from '../components/MenuButton'
import { Scrub } from '../components/Scrub'
import { NameFaces } from './nameFaces'
import { MediaBrowser } from './mediaBrowser'
import { AddToExistingCollection, PublishCollection } from './publishCollection'
import { WorkspaceDialog } from './WorkspaceDialog'
import type { Project } from './model'
import { PersonMedia, TaggedMedia, TagMedia } from './taggedMedia'
import { PageBoundary } from './pageBoundary'
import { TaxonomyImportButton, TaxonomyManager } from '../components/TaxonomyManager'
import { ANALYSIS_REFRESH_KEYS, invalidateKeys } from '../queryKeys'
import { go, type Stage, type View } from '../route'
import { useRemembered } from '../routeHooks'

// Loaded only when first opened.
const ReviewScreen = lazy(() => import('../screens/ReviewScreen').then(m => ({ default: m.ReviewScreen })))
const PlayersScreen = lazy(() => import('../screens/PlayersScreen').then(m => ({ default: m.PlayersScreen })))
const GroupsScreen = lazy(() => import('../screens/GroupsScreen').then(m => ({ default: m.GroupsScreen })))
const ExportScreen = lazy(() => import('../screens/ExportScreen').then(m => ({ default: m.ExportScreen })))
const PreProcess = lazy(() => import('./preProcess').then(m => ({ default: m.PreProcess })))

const loading = <p role="status" className="pw-loading">Loading…</p>
const LOADED = ['created', 'scanning', 'scanned']
const stageOf = (status: string): Stage => LOADED.includes(status) ? 'loaded' : status === 'completed' ? 'processed' : 'processing'
const STAGE_TITLES: Record<Stage, string> = { loaded: 'Loaded media', processing: 'Processing', processed: 'Processed' }
const back = (fallback: View) => { if (window.history.length > 1) window.history.back(); else go(fallback) }

/** `view` is this section's last address; it stays put while Settings or Profile is on screen. */
export function Processing({ active, view, query, projects, save, onPublished }: { active: boolean; view: View; query: URLSearchParams; projects: Project[]; save: (p: Project[]) => void; onPublished: (id: string) => void }) {
  const [importing, setImporting] = useState(false)
  // A camera card is copied by this computer, so only the desktop window offers it. An import that
  // was left unfinished, or finished but not yet added, opens the dialog once so it is not forgotten.
  const [importingCard, setImportingCard] = useState(false)
  const cardImport = useQuery({ queryKey: ['card-import'], queryFn: api.cardImportStatus, enabled: isTauri() })
  const [cardNoticed, setCardNoticed] = useState(false)
  useEffect(() => {
    // Never on a section that is out of sight: a dialog there would freeze the page unseen.
    if (!active || cardNoticed || !cardImport.data) return
    setCardNoticed(true)
    if (cardImport.data.state !== 'idle') setImportingCard(true)
  }, [active, cardImport.data, cardNoticed])
  const [selected, setSelected] = useState<Media[] | null>(null)
  const [addingToExisting, setAddingToExisting] = useState<Media[] | null>(null)
  const [managingTags, setManagingTags] = useRemembered('manage-tags', false)
  const [sourceMenu, setSourceMenu] = useState<{ shootId: number; x: number; y: number } | null>(null)
  const [renamingSource, setRenamingSource] = useState<ShootSummary | null>(null)
  const [busySourceId, setBusySourceId] = useState<number | null>(null)
  const queryClient = useQueryClient()
  const pushNotice = useUi(state => state.pushNotice)
  const shoots = useQuery({ queryKey: ['shoots'], queryFn: api.listShoots })
  const session = useQuery({ queryKey: ['catalogueSession'], queryFn: api.catalogueSessionStatus })
  const isAdmin = session.data?.isAdmin === true
  const everyShoot = shoots.data ?? []
  const loadedJobs = everyShoot.filter(shoot => LOADED.includes(shoot.status))
  const processedJobs = everyShoot.filter(shoot => shoot.status === 'completed')
  const activeJobs = everyShoot.filter(shoot => !LOADED.includes(shoot.status) && shoot.status !== 'completed')
  const waiting = loadedJobs.filter(shoot => shoot.status === 'scanned')
  // What has been through a stage stays on it, finished, so nothing seems to disappear.
  const latest = (when: (shoot: ShootSummary) => string | null) => (a: ShootSummary, b: ShootSummary) => (when(b) ?? '').localeCompare(when(a) ?? '')
  const doneLoading = [...activeJobs, ...processedJobs].sort(latest(shoot => shoot.processingStartedAt ?? shoot.createdAt))
  const doneProcessing = [...processedJobs].sort(latest(shoot => shoot.processingCompletedAt ?? shoot.updatedAt))
  // Says so when a folder finishes, wherever the person is by then.
  const before = useRef(new Map<number, string>())
  useEffect(() => {
    for (const shoot of everyShoot) {
      const was = before.current.get(shoot.id)
      if (was && stageOf(was) === 'processing' && shoot.status === 'completed') pushNotice({ level: 'success', message: `${shoot.name} has finished processing.${shoot.unknownClusterCount > 0 ? ` ${shoot.unknownClusterCount} ${shoot.unknownClusterCount === 1 ? 'person' : 'people'} to name.` : ''}`, to: `#/processed/${shoot.id}` })
      before.current.set(shoot.id, shoot.status)
    }
    // The time it finished is written a moment after the folder says it has.
    if (!processedJobs.some(shoot => shoot.processingStartedAt && !shoot.processingCompletedAt)) return
    const again = window.setTimeout(() => void queryClient.invalidateQueries({ queryKey: ['shoots'] }), 1500)
    return () => window.clearTimeout(again)
  }, [shoots.data])
  const menuSource = shoots.data?.find(shoot => shoot.id === sourceMenu?.shootId)
  const openSourceMenu = (shoot: ShootSummary, event: MouseEvent<HTMLElement>) => {
    event.preventDefault(); event.stopPropagation()
    const rect = event.currentTarget.getBoundingClientRect()
    const fromPointer = event.type === 'contextmenu'
    setSourceMenu({ shootId: shoot.id, x: fromPointer ? event.clientX : rect.right, y: fromPointer ? event.clientY : rect.bottom + 4 })
  }
  const refreshSources = async () => { await queryClient.invalidateQueries({ queryKey: ['shoots'] }) }
  const refreshAnalysis = async () => {
    await invalidateKeys(queryClient, ANALYSIS_REFRESH_KEYS)
  }
  const reprocessSource = async (shoot: ShootSummary) => {
    if (!await confirmAction(`Re-process “${shoot.name}”?\n\nSKWAD will replace detected faces, face matches, unknown groups, and AI albums. Named people, your own groups and the original files stay.`, 'Re-process', false)) return
    setBusySourceId(shoot.id)
    try {
      const queued = await api.reanalyseShoot(shoot.id)
      await refreshAnalysis()
      pushNotice({ level: 'success', message: queued > 0 ? `Re-processing ${queued} file${queued === 1 ? '' : 's'} in ${shoot.name}.` : `${shoot.name} has no files to re-process.` })
    } catch (error) {
      pushNotice({ level: 'error', message: String(error) })
    } finally {
      setBusySourceId(null)
    }
  }
  const removeSource = async (shoot: ShootSummary) => {
    if (!await confirmAction(`Remove “${shoot.name}” from Media Processing?\n\nIts index, analysis and previews are removed, and it leaves anything it was added to. The original photos and videos are not touched.`, 'Remove folder')) return
    setBusySourceId(shoot.id)
    try {
      await api.deleteShootIndex(shoot.id)
      await refreshSources()
      pushNotice({ level: 'success', message: `${shoot.name} was removed. Original files were not touched.` })
    } catch (error) {
      pushNotice({ level: 'error', message: String(error) })
    } finally {
      setBusySourceId(null)
    }
  }
  // Administrators only (the server refuses everyone else): removes the index
  // like "Remove indexed data" and also deletes the generated thumbnails and
  // previews no other collection uses, to free disk space.
  const clearScannedSource = async (shoot: ShootSummary) => {
    if (!await confirmAction(`Clear scanned data for “${shoot.name}”?\n\nIts index, analysis, and the previews nothing else uses are removed. The original photos and videos are not touched.`, 'Clear scanned data')) return
    setBusySourceId(shoot.id)
    try {
      await api.clearSelectedScannedData([shoot.id])
      await refreshSources()
      pushNotice({ level: 'success', message: `Cleared scanned data for ${shoot.name}. Original files were not touched.` })
    } catch (error) {
      pushNotice({ level: 'error', message: String(error) })
    } finally {
      setBusySourceId(null)
    }
  }
  // Releases a loaded folder into face analysis. Only a folder that has finished its scan can start.
  const startFolders = async (folders: ShootSummary[]) => {
    for (const shoot of folders) {
      setBusySourceId(shoot.id)
      try {
        await api.startProcessing(shoot.id)
        pushNotice({ level: 'success', message: `${shoot.name} is processing.`, to: '#/processing' })
      } catch (error) {
        pushNotice({ level: 'error', message: String(error) })
      } finally {
        setBusySourceId(null)
      }
    }
    await refreshSources()
  }
  const goStage = (next: Stage) => go({ name: 'stage', stage: next })
  const openMedia = (shoot: ShootSummary) => go({ name: 'folder', shootId: shoot.id })
  const openForTagging = (shoot: ShootSummary) => go({ name: 'tag', shootId: shoot.id, step: 'faces' })
  // The folder this address is about, if it is about one.
  const viewShootId = view.name === 'tag' || view.name === 'folder' ? view.shootId : null
  const viewShoot = viewShootId === null ? undefined : everyShoot.find(shoot => shoot.id === viewShootId)
  const gone = viewShootId !== null && shoots.isSuccess && !shoots.isFetching && !viewShoot
  const tab: Stage = view.name === 'stage' ? view.stage : view.name === 'folder' && viewShoot ? stageOf(viewShoot.status) : view.name === 'reference' ? 'loaded' : 'processed'
  const referencePeople = view.name === 'reference'
  const stageTitle = STAGE_TITLES[tab]
  const tagging = view.name === 'tag' && !gone ? view : null
  const step = tagging && (tagging.step === 'faces' || tagging.step === 'review') ? 'faces' : 'groups'
  const goStep = (next: 'faces' | 'review' | 'groups' | 'grouping' | 'people' | 'export') => { if (tagging) go({ name: 'tag', shootId: tagging.shootId, step: next }) }
  // Matches the second opinion doubts are counted on the way to them: nothing else in the steps shows them.
  const suggested = useQuery({ queryKey: ['faces', tagging?.shootId, 'to-check'], queryFn: () => api.listFaces({ shootId: tagging!.shootId, assignment: 'suggested', limit: 5000 }), enabled: tagging !== null })
  const toCheck = (suggested.data ?? []).filter(needsCheck).length
  // The sorting screens read the folder from the store, so it follows the address before they draw.
  const people = query.get('people') ?? ''
  const [storeReady, setStoreReady] = useState<string | null>(null)
  const storeKey = tagging ? `${tagging.shootId}:${tagging.step}:${people}` : null
  useLayoutEffect(() => {
    if (!tagging) return
    const ids = people.split(',').map(Number).filter(Boolean)
    useUi.setState({ activeShootId: tagging.shootId, screen: tagging.step === 'review' ? 'review' : tagging.step === 'export' ? 'export' : tagging.step === 'grouping' ? 'groups' : 'albums', exportPersonIds: tagging.step === 'export' && ids.length ? ids : null })
    setStoreReady(storeKey)
  }, [storeKey])
  const ready = storeKey !== null && storeReady === storeKey
  return <>
    {/* Pages about one folder or person are headed by its name instead. */}
    {(view.name === 'stage' || view.name === 'reference') && <header className="pw-heading pw-processing-heading"><div><span className="pw-eyebrow">Your reusable library</span><h1>Media Processing</h1><p>Load media, process it, then tag the faces SKWAD found.</p></div><div className="actions">{isTauri() && <button onClick={() => setImportingCard(true)}>Add from a camera card</button>}<button onClick={() => go({ name: 'reference', personId: null })}>Reference people</button><button className="primary" onClick={() => setImporting(true)}>Add media</button></div></header>}
    <nav className="pw-flow" aria-label="Media workflow">
      {([['loaded', 'Loaded media', loadedJobs.length], ['processing', 'Processing', activeJobs.length], ['processed', 'Processed', processedJobs.length]] as const).map(([id, title, count], index) =>
        <button key={id} className={id === 'processing' && activeJobs.length > 0 ? 'live' : undefined} aria-pressed={tab === id && !referencePeople} onClick={() => goStage(id)}>
          <span>{index + 1}. {title}</span>{count > 0 && <span className="pw-flow-count">{count}</span>}
          {id === 'processing' && activeJobs.length > 0 && <FlowProgress shootIds={activeJobs.map(shoot => shoot.id)} />}
        </button>)}
    </nav>
    {shoots.isError && <p role="alert" className="pw-error">Media sources could not be loaded. <button onClick={() => void shoots.refetch()}>Retry</button></p>}
    {view.name === 'reference' && <>
      <nav className="pw-breadcrumb" aria-label="Breadcrumb"><button onClick={() => goStage('loaded')}>Loaded media</button><span>/</span>{view.personId === null ? <span aria-current="page">Reference people</span> : <button onClick={() => go({ name: 'reference', personId: null })}>Reference people</button>}</nav>
      <p className="pw-help">Enrol the people you already know, with a reference photo, before processing so SKWAD can recognise them.</p>
      <Suspense fallback={loading}><PreProcess personId={view.personId} /></Suspense>
    </>}
    {gone && <div className="empty-state pw-empty"><h2>That folder is no longer here</h2><p>It may have been removed, or the address is from another library.</p><button className="primary" onClick={() => goStage('processed')}>Go to Processed</button></div>}
    {view.name === 'folder' && !gone && <>
      <nav className="pw-breadcrumb" aria-label="Breadcrumb"><button onClick={() => goStage(tab)}>{stageTitle}</button><span>/</span><span aria-current="page">{view.shootId === null ? 'All media' : viewShoot?.name ?? 'Folder'}</span></nav>
      <div className="pw-toolbar pw-page-head"><h1 className="pw-page-title">{view.shootId === null ? 'All media' : viewShoot?.name ?? 'Folder'}</h1>
        {viewShoot?.status === 'scanned' && <><span className="pw-muted">Loaded, waiting for you to start processing</span><button className="primary" disabled={busySourceId === viewShoot.id} onClick={() => void startFolders([viewShoot])}>Start processing</button></>}
        {viewShoot?.status === 'completed' && <><button onClick={() => go({ name: 'tag', shootId: viewShoot.id, step: 'export' })}>Export</button><button className="primary" onClick={() => openForTagging(viewShoot)}>Name faces</button></>}
      </div>
      {view.shootId === null && <p className="pw-help">Every imported folder together, to find a person or missing media.</p>}
      <MediaBrowser key={view.shootId ?? 'all'} shootId={view.shootId ?? undefined} />
    </>}
    {view.name === 'person' && <PersonMedia personId={view.personId} onBack={() => back({ name: 'stage', stage: 'processed' })} />}
    {view.name === 'tagged' && <TagMedia tag={view.tag} value={view.value} onBack={() => back({ name: 'stage', stage: 'processed' })} />}
    {view.name === 'stage' && tab === 'loaded' && <>
      <p className="pw-help">Folders you add are scanned and shown here. Check what was loaded, then start processing.</p>
      <div className="pw-toolbar"><span>{loadedJobs.length} loaded</span><button className="primary" disabled={waiting.length === 0 || busySourceId !== null} onClick={() => void startFolders(waiting)}>Start all ({waiting.length})</button></div>
      {shoots.isPending && <p role="status" className="pw-loading">Loading media…</p>}
      <div className="pw-card-grid">{loadedJobs.map(shoot => <ImportCollectionCard key={shoot.id} shoot={shoot} onOpen={() => openMedia(shoot)} onActions={event => openSourceMenu(shoot, event)} action={shoot.status === 'scanned' ? <button className="primary" disabled={busySourceId === shoot.id} onClick={() => void startFolders([shoot])}>Start processing</button> : <span className="pw-muted">Scanning…</span>} />)}</div>
      {!shoots.isPending && loadedJobs.length === 0 && (doneLoading.length === 0
        ? <div className="empty-state pw-empty"><h2>No media waiting</h2><p>Add a folder from a NAS or a camera card. It will wait here until you start processing it.</p><button className="primary" onClick={() => setImporting(true)}>Add media</button></div>
        : <div className="stage-clear"><Icon name="check" /><span>Everything you loaded has been started.</span><button onClick={() => setImporting(true)}>Add more</button></div>)}
      <StageRecords title="Loaded and started" shoots={doneLoading} render={shoot => <StageRecord key={shoot.id} shoot={shoot} stage="loaded" onOpen={() => { if (shoot.status === 'completed') openForTagging(shoot); else goStage('processing') }} onActions={event => openSourceMenu(shoot, event)} />} />
    </>}
    {view.name === 'stage' && tab === 'processing' && <>
      <p className="pw-help">SKWAD is finding faces, recognising people and grouping them. Finished folders move to Processed by themselves.</p>
      {activeJobs.length > 0 && <div className="pw-jobs">{activeJobs.map(shoot => <JobCard key={shoot.id} shoot={shoot} live onOpen={() => openMedia(shoot)} onActions={event => openSourceMenu(shoot, event)} />)}</div>}
      {!shoots.isPending && activeJobs.length === 0 && (doneProcessing.length === 0
        ? <div className="empty-state pw-empty"><h2>Nothing is processing</h2><p>{waiting.length > 0 ? `${waiting.length} folder${waiting.length === 1 ? ' is' : 's are'} loaded and waiting.` : 'Add media, then start it from Loaded media.'}</p>{waiting.length > 0 && <button className="primary" onClick={() => goStage('loaded')}>Go to Loaded media</button>}</div>
        : <div className="stage-clear"><Icon name="check" /><span>{waiting.length > 0 ? `Nothing is processing. ${waiting.length} folder${waiting.length === 1 ? ' is' : 's are'} waiting to start.` : 'All processing is finished.'}</span>{waiting.length > 0 && <button onClick={() => goStage('loaded')}>Go to Loaded media</button>}</div>)}
      <StageRecords title="Finished" shoots={doneProcessing} render={shoot => <StageRecord key={shoot.id} shoot={shoot} stage="processing" onOpen={() => openForTagging(shoot)} onActions={event => openSourceMenu(shoot, event)} />} />
    </>}
    {view.name === 'stage' && tab === 'processed' && <>
      <p className="pw-help">Open a folder to name the faces SKWAD found. Naming a face forms that person's group.</p>
      <div className="pw-toolbar"><span>{processedJobs.length} processed</span><button onClick={() => go({ name: 'folder', shootId: null })}>Search all media</button></div>
      <div className="pw-card-grid">{processedJobs.map(shoot => <ImportCollectionCard key={shoot.id} shoot={shoot} onOpen={() => openForTagging(shoot)} onActions={event => openSourceMenu(shoot, event)} action={<button className="primary" onClick={() => openForTagging(shoot)}>Name faces</button>} />)}</div>
      {!shoots.isPending && processedJobs.length === 0 && <div className="empty-state pw-empty"><h2>Nothing processed yet</h2><p>Folders appear here when processing finishes, ready for you to tag their faces.</p></div>}
    </>}
    {tagging && <>
      <nav className="pw-breadcrumb" aria-label="Breadcrumb"><button onClick={() => goStage('processed')}>Processed</button><span>/</span><span aria-current="page">{viewShoot?.name ?? 'Folder'}</span></nav>
      <div className="pw-toolbar pw-page-head"><h1 className="pw-page-title">{viewShoot?.name ?? 'Folder'}</h1>{step === 'faces' && <button onClick={() => goStep(tagging.step === 'review' ? 'faces' : 'review')}>{tagging.step === 'review' ? 'Back to naming faces' : `Review automatic matches${toCheck > 0 ? ` · ${toCheck} to check` : ''}`}</button>}<button onClick={() => go({ name: 'folder', shootId: tagging.shootId })}>See all files</button></div>
      <nav className="pw-tabs pw-steps" aria-label="Tagging steps"><button aria-pressed={step === 'faces'} onClick={() => goStep('faces')}>1. Name faces</button><button aria-pressed={step === 'groups'} onClick={() => goStep('groups')}>2. Groups</button></nav>
      {!ready ? loading : <PageBoundary key={tagging.step} onLeave={() => goStage('processed')}><Suspense fallback={loading}>{
        tagging.step === 'faces' || tagging.step === 'review' ? <>
          {tagging.step === 'review' ? <div className="pw-existing" key={`${tagging.shootId}-review`}><ReviewScreen /></div> : <NameFaces key={tagging.shootId} shootId={tagging.shootId} onContinue={() => goStep('groups')} />}
        </> : tagging.step === 'export' ? <><div className="pw-toolbar"><button onClick={() => goStep('groups')}>Back to groups</button></div><div className="pw-existing" key={storeKey}><ExportScreen /></div></>
        : tagging.step === 'grouping' ? <><div className="pw-toolbar"><button onClick={() => goStep('groups')}>Back to groups</button></div><div className="pw-existing" key={tagging.shootId}><GroupsScreen /></div></>
        : tagging.step === 'people' ? <><nav className="pw-breadcrumb" aria-label="Breadcrumb"><button onClick={() => goStep('groups')}>Groups</button><span>/</span><span aria-current="page">Manage people</span></nav><div className="pw-existing"><PlayersScreen /></div></>
        : <>
          {managingTags && <div className="card taxonomy-card"><div className="pw-toolbar"><strong>Tag list</strong><TaxonomyImportButton /><button onClick={() => setManagingTags(false)}>Hide</button></div><TaxonomyManager /></div>}
          <TaggedMedia key={tagging.shootId} folders={[{ id: tagging.shootId, name: viewShoot?.name ?? 'This folder' }, ...processedJobs.filter(shoot => shoot.id !== tagging.shootId)]} onExport={(shootId, personIds) => go({ name: 'tag', shootId, step: 'export' }, { query: { people: personIds.join(',') } })} actions={<>
            <MenuButton label="More" text="More" className="pw-more" items={[
              { label: 'Manage people', run: () => goStep('people') },
              { label: 'Manual grouping', run: () => goStep('grouping') },
              { label: managingTags ? 'Hide tag list' : 'Tag list and import', run: () => setManagingTags(!managingTags) },
            ]} />
            <button className="primary" onClick={() => goStep('export')}>Export folder</button>
          </>} />
        </>
      }</Suspense></PageBoundary>}
    </>}
    {sourceMenu && menuSource && <SourceContextMenu shoot={menuSource} x={sourceMenu.x} y={sourceMenu.y} busy={busySourceId === menuSource.id} onClose={() => setSourceMenu(null)} onOpen={() => openMedia(menuSource)} onReprocess={() => void reprocessSource(menuSource)} onRename={() => setRenamingSource(menuSource)} onShowFolder={() => void api.openPath(menuSource.sourcePath).catch(error => pushNotice({ level: 'error', message: String(error) }))} onRemove={() => void removeSource(menuSource)} onClearScanned={isAdmin ? () => void clearScannedSource(menuSource) : undefined} />}
    {renamingSource && <RenameSourceDialog shoot={renamingSource} onClose={() => setRenamingSource(null)} onSave={async name => { setBusySourceId(renamingSource.id); try { await api.renameShoot(renamingSource.id, name); await refreshSources(); setRenamingSource(null); pushNotice({ level: 'success', message: `Renamed to ${name}.` }) } catch (error) { pushNotice({ level: 'error', message: String(error) }) } finally { setBusySourceId(null) } }} busy={busySourceId === renamingSource.id} />}
    {importingCard && <WorkspaceDialog title="Add media from a camera card" onClose={() => setImportingCard(false)}><CardImport onClose={() => setImportingCard(false)} onCreated={() => { goStage('loaded'); setImportingCard(false) }} /></WorkspaceDialog>}
    {importing && <ImportMedia onClose={() => setImporting(false)} onCreated={() => { goStage('loaded'); setImporting(false) }} />}
    {selected && <PublishCollection media={selected} projects={projects} save={save} onClose={() => setSelected(null)} onPublished={id => { setSelected(null); onPublished(id) }} />}
    {addingToExisting && <AddToExistingCollection media={addingToExisting} projects={projects} save={save} onClose={() => setAddingToExisting(null)} onAdded={(_projectId, _collectionId, added) => { setAddingToExisting(null); pushNotice({ level: 'success', message: added > 0 ? `Added ${added} file${added === 1 ? '' : 's'} to the collection.` : 'Those files were already in that collection.' }) }} />}
  </>
}


function JobCard({ shoot, live = false, onOpen, onActions }: { shoot: ShootSummary; live?: boolean; onOpen: () => void; onActions: (event: MouseEvent<HTMLButtonElement>) => void }) {
  return <article className={`pw-job${live ? ' is-live' : ''}`} onContextMenu={onActions}><div className="pw-job-heading"><div><h2>{shoot.name}</h2><p>{shoot.photoCount} photos · {shoot.videoCount} videos</p></div><span className={`badge ${shoot.status}`}>{shoot.status === 'completed' ? 'Ready' : shoot.status}</span><button onClick={onOpen}>Open media</button><button onClick={onActions}>Actions</button></div>{live && <LiveJobProgress shootId={shoot.id} />}<JobDetails shootId={shoot.id} paused={shoot.status === 'paused'} label={live ? 'View processing details and controls' : 'Processing summary'} /></article>
}

function LiveJobProgress({ shootId }: { shootId: number }) {
  const eventProgress = useUi(state => state.progress[shootId])
  const initial = useQuery({ queryKey: ['workspace-progress-summary', shootId], queryFn: () => api.getProgress(shootId), refetchInterval: 5000 })
  const progress = eventProgress ?? initial.data
  if (!progress) return <p className="pw-help">Loading progress…</p>
  const finished = progress.mediaAnalysed + progress.mediaFailed
  return <div className="pw-job-progress"><div className="pw-job-progress-copy"><strong>{progress.percent.toFixed(1)}%</strong><span>{progress.stage} · {finished} of {progress.mediaTotal} analysed</span></div><div className="pw-mini-progress" aria-label={`${progress.percent.toFixed(1)}% processed`}><span style={{ width: `${Math.min(100, progress.percent)}%` }} /></div></div>
}

function JobDetails({ shootId, paused, defaultExpanded = false, label }: { shootId: number; paused: boolean; defaultExpanded?: boolean; label: string }) {
  const [expanded, setExpanded] = useState(defaultExpanded)
  const initial = useQuery({ queryKey: ['workspace-progress', shootId], queryFn: () => api.getProgress(shootId), enabled: expanded })
  useEffect(() => {
    if (initial.data && !useUi.getState().progress[shootId]) useUi.getState().setProgress({ ...initial.data, paused })
  }, [initial.data, shootId, paused])
  return <details open={expanded} onToggle={e => setExpanded(e.currentTarget.open)}><summary>{label}</summary>{expanded && <>{initial.isError && <p role="alert">Could not load progress. <button onClick={() => void initial.refetch()}>Retry</button></p>}<ProgressPanel shootId={shootId} /></>}</details>
}

function ImportMedia({ onClose, onCreated }: { onClose: () => void; onCreated: (id: number) => void }) {
  const [folder, setFolder] = useState('')
  const [name, setName] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const client = useQueryClient()
  const browse = async () => { try { const result = await pickFolder('Choose a media folder'); if (result !== null) { setFolder(result); if (!name) setName(result.replaceAll('\\', '/').split('/').filter(Boolean).pop() ?? '') } } catch (e) { setError(String(e)) } }
  return <WorkspaceDialog title="Add media" onClose={() => { if (!busy) onClose() }}><form onSubmit={async e => { e.preventDefault(); setBusy(true); setError(''); try { const result = await api.createShoot(name.trim(), folder.trim(), undefined, true); await client.invalidateQueries({ queryKey: ['shoots'] }); onCreated(result.id) } catch (e) { setError(String(e)) } finally { setBusy(false) } }}>
    <p>Choose a folder of photos and videos. Files stay in their original location. SKWAD scans the folder and lists it under Loaded media; processing starts when you press Start.</p>
    <label className="field">Media folder<div className="actions"><input required autoFocus value={folder} disabled={busy} onChange={e => setFolder(e.target.value)} placeholder="Select or enter a folder path" /><button type="button" disabled={busy} onClick={() => void browse()}>Browse</button></div></label>
    <label className="field">Name<input required value={name} disabled={busy} onChange={e => setName(e.target.value)} placeholder="e.g. BGIS 2026" /></label>
    <p className="pw-help">Once processed, name the faces to form each person's group, then export.</p>
    {error && <p className="pw-error" role="alert">{error}</p>}<div className="pw-dialog-actions"><button type="button" disabled={busy} onClick={onClose}>Cancel</button><button className="primary" disabled={busy || !folder.trim() || !name.trim()}>{busy ? 'Adding…' : 'Add media'}</button></div>
  </form></WorkspaceDialog>
}

function ImportCollectionCard({ shoot, onOpen, onActions, action }: { shoot: ShootSummary; onOpen: () => void; onActions: (event: MouseEvent<HTMLButtonElement>) => void; action?: ReactNode }) {
  const cover = useQuery({ queryKey: ['media', shoot.id, 'collection-cover'], queryFn: () => api.listMedia({ shootId: shoot.id, limit: 1 }) })
  const mediaId = cover.data?.find(item => item.thumbnailPath)?.id
  const [failed, setFailed] = useState(false)
  const [near, setNear] = useState(false)
  const inside = useQuery({ queryKey: ['media', shoot.id, 'cover-sweep'], queryFn: () => api.listMedia({ shootId: shoot.id, limit: 120 }), enabled: near, staleTime: 60_000 })
  const status = shoot.status === 'created' || shoot.status === 'scanning' ? 'Loading' : shoot.status
  const toName = shoot.status === 'completed' ? shoot.unknownClusterCount : 0
  return <article className="pw-cover-card" onContextMenu={onActions}>
    <button className="pw-card-open" onClick={onOpen}>
      <Scrub ids={(inside.data ?? []).filter(item => item.thumbnailPath).map(item => item.id)} onNear={() => setNear(true)}><span className="pw-cover">{mediaId != null && !failed ? <img src={thumbUrl(mediaId)} alt="" loading="lazy" onError={() => setFailed(true)} /> : <Icon name="folder" />}</span></Scrub>
      <span className="pw-card-body"><span className="pw-card-title"><h2>{shoot.name}</h2>{shoot.status !== 'completed' && shoot.status !== 'scanned' && <span className={`badge ${shoot.status}`}>{status}</span>}</span>
        <span className="pw-card-facts"><span>{shoot.photoCount} photo{shoot.photoCount === 1 ? '' : 's'}</span>{shoot.videoCount > 0 && <span>{shoot.videoCount} video{shoot.videoCount === 1 ? '' : 's'}</span>}{toName > 0 && <span className="todo">{toName} to name</span>}</span></span>
    </button>
    {action && <div className="pw-card-primary">{action}</div>}
    <button className="pw-card-actions icon-button" aria-haspopup="menu" title="Actions" aria-label={`Actions for ${shoot.name}`} onClick={onActions}><Icon name="more" /></button>
  </article>
}

const RECORDS_SHOWN = 5

/** The folders that have finished with a stage, newest first. */
function StageRecords({ title, shoots, render }: { title: string; shoots: ShootSummary[]; render: (shoot: ShootSummary) => ReactNode }) {
  const [all, setAll] = useState(false)
  if (shoots.length === 0) return null
  return <section className="stage-records" aria-label={title}>
    <h2>{title}<span>{shoots.length}</span></h2>
    <div>{(all ? shoots : shoots.slice(0, RECORDS_SHOWN)).map(render)}</div>
    {!all && shoots.length > RECORDS_SHOWN && <button className="quiet" onClick={() => setAll(true)}>Show all {shoots.length}</button>}
  </section>
}

const took = (ms: number) => ms < 60_000 ? `${Math.max(1, Math.round(ms / 1000))} s` : ms < 3_600_000 ? `${Math.round(ms / 60_000)} min` : `${Math.floor(ms / 3_600_000)} h ${Math.round((ms % 3_600_000) / 60_000)} min`
const clock = (iso: string) => { const at = new Date(iso); return Number.isNaN(at.getTime()) ? '' : at.toLocaleString(undefined, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' }) }

/** One folder's finished pass through a stage: its bar is full and quiet, and it leads to where the folder is now. */
function StageRecord({ shoot, stage, onOpen, onActions }: { shoot: ShootSummary; stage: 'loaded' | 'processing'; onOpen: () => void; onActions: (event: MouseEvent<HTMLElement>) => void }) {
  const cover = useQuery({ queryKey: ['media', shoot.id, 'collection-cover'], queryFn: () => api.listMedia({ shootId: shoot.id, limit: 1 }) })
  const mediaId = cover.data?.find(item => item.thumbnailPath)?.id
  const running = stageOf(shoot.status) === 'processing'
  const live = useUi(state => state.progress[shoot.id]?.percent)
  const asked = useQuery({ queryKey: ['workspace-progress-summary', shoot.id], queryFn: () => api.getProgress(shoot.id), refetchInterval: 5000, enabled: running })
  const percent = live ?? asked.data?.percent
  const files = shoot.photoCount + shoot.videoCount
  const facts = stage === 'loaded'
    ? [`${files} file${files === 1 ? '' : 's'} loaded`, shoot.processingStartedAt && `started ${clock(shoot.processingStartedAt)}`]
    : [`${files} file${files === 1 ? '' : 's'}`, shoot.processingCompletedAt && `finished ${clock(shoot.processingCompletedAt)}`, shoot.processingDurationMs != null && `took ${took(shoot.processingDurationMs)}`]
  const now = running
    ? shoot.status === 'paused' ? 'Paused' : shoot.status === 'failed' ? 'Needs attention' : `Processing${percent === undefined ? '' : ` ${Math.round(percent)}%`}`
    : shoot.unknownClusterCount > 0 ? `${shoot.unknownClusterCount} to name` : shoot.faceCount > 0 ? 'All named' : 'No faces found'
  return <button type="button" className="stage-record" onClick={onOpen} onContextMenu={onActions} title={running ? 'See its progress' : 'Open it to name faces'}>
    <span className="stage-record-cover">{mediaId != null ? <img src={thumbUrl(mediaId)} alt="" loading="lazy" /> : <Icon name="folder" />}</span>
    <span className="stage-record-text"><strong>{shoot.name}</strong><small>{facts.filter(Boolean).join(' · ')}</small></span>
    <span className="stage-record-bar"><i /><Icon name="check" /><span>{stage === 'loaded' ? 'Loaded' : 'Processed'}</span></span>
    <span className={`stage-record-now${running && shoot.status !== 'paused' && shoot.status !== 'failed' ? ' live' : ''}${!running && shoot.unknownClusterCount > 0 ? ' todo' : ''}`}>{now}</span>
    <Icon name="next" className="stage-record-go" />
  </button>
}

/** How far along everything being processed is, drawn under its stage. */
function FlowProgress({ shootIds }: { shootIds: number[] }) {
  const progress = useUi(state => state.progress)
  const first = useQuery({ queryKey: ['workspace-progress-summary', shootIds[0]], queryFn: () => api.getProgress(shootIds[0]!), refetchInterval: 5000 })
  const known = shootIds.flatMap((id, i) => { const at = progress[id]?.percent ?? (i === 0 ? first.data?.percent : undefined); return at === undefined ? [] : [at] })
  if (known.length === 0) return null
  const percent = known.reduce((sum, at) => sum + at, 0) / known.length
  return <><span className="pw-flow-percent">{Math.round(percent)}%</span><i className="pw-flow-bar" style={{ width: `${percent}%` }} /></>
}

function SourceContextMenu({ shoot, x, y, busy, onClose, onOpen, onReprocess, onRename, onShowFolder, onRemove, onClearScanned }: { shoot: ShootSummary; x: number; y: number; busy: boolean; onClose: () => void; onOpen: () => void; onReprocess: () => void; onRename: () => void; onShowFolder: () => void; onRemove: () => void; onClearScanned?: () => void }) {
  const menu = useMenuKeys<HTMLDivElement>(onClose)
  const run = (action: () => void) => { onClose(); action() }
  return <div className="pw-context-layer" onClick={onClose} onContextMenu={event => { event.preventDefault(); onClose() }}><div ref={menu} className="pw-context-menu" role="menu" aria-label={`${shoot.name} media collection actions`} style={{ left: Math.min(x, window.innerWidth - 230), top: Math.min(y, window.innerHeight - 280) }} onClick={event => event.stopPropagation()}><strong>Media collection actions</strong><button autoFocus role="menuitem" onClick={() => run(onOpen)}>Open media</button><button role="menuitem" disabled={busy} onClick={() => run(onReprocess)}>Re-process data</button><button role="menuitem" disabled={busy} onClick={() => run(onRename)}>Rename</button><button role="menuitem" onClick={() => run(onShowFolder)}>Show source folder</button><button role="menuitem" className="danger" disabled={busy} onClick={() => run(onRemove)}>Remove indexed data</button>{onClearScanned && <button role="menuitem" className="danger" disabled={busy} onClick={() => run(onClearScanned)}>Clear scanned data</button>}</div></div>
}

function RenameSourceDialog({ shoot, busy, onClose, onSave }: { shoot: ShootSummary; busy: boolean; onClose: () => void; onSave: (name: string) => Promise<void> }) {
  const [name, setName] = useState(shoot.name)
  return <WorkspaceDialog title="Rename media collection" onClose={onClose}><form onSubmit={event => { event.preventDefault(); void onSave(name.trim()) }}><label className="field">Name<input autoFocus required maxLength={120} disabled={busy} value={name} onChange={event => setName(event.target.value)} /></label><p className="pw-help">This changes the collection name only. The source folder stays where it is.</p><div className="pw-dialog-actions"><button type="button" disabled={busy} onClick={onClose}>Cancel</button><button className="primary" disabled={busy || !name.trim()}>{busy ? 'Saving…' : 'Save name'}</button></div></form></WorkspaceDialog>
}
