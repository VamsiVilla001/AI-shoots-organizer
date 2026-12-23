import { useEffect, useMemo, useRef, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import type { ClusterSummary, PersonSummary } from '@skwad/shared-types'
import * as api from '../api'
import { confirmAction } from '../components/ConfirmHost'
import { FaceCrop } from '../components/FaceCrop'
import { NamePicker } from '../components/NamePicker'
import { TAG_KEYS, useTaxonomy } from '../components/TagPicker'
import { clusterTagKey } from '../screens/AlbumsScreen'
import { useUi } from '../store'
import { go } from '../route'
import { usePreference, useRemembered } from '../routeHooks'
import { nameStatus, summariseFaces, type NamedPerson } from './faces'

type Known = Map<string, { name: string; team: string | null }>
/** How long a finished card takes to fold away; matches `.leaving` in interactive.css. */
const LEAVING_MS = 260

/**
 * Step 1 of a processed folder: the faces SKWAD found, one card per person,
 * each with a box to type a name. Naming a face forms that person's group.
 * Identical faces are already one card (the clusters), and clusters named the
 * same person fold into one person, so nothing appears twice.
 */
export function NameFaces({ shootId, onContinue }: { shootId: number; onContinue: () => void }) {
  const queryClient = useQueryClient()
  const pushNotice = useUi(s => s.pushNotice)
  const clusters = useQuery({ queryKey: ['clusters', shootId, 'all'], queryFn: () => api.listClusters(shootId, true) })
  const people = useQuery({ queryKey: ['people'], queryFn: () => api.listPeople(null) })
  const roster = useQuery({ queryKey: ['roster'], queryFn: api.listRoster })
  const taxonomy = useTaxonomy()
  const [continuing, setContinuing] = useState(false)
  const [mode, setMode] = usePreference<'all' | 'one'>('naming', 'all')
  /** The person shown when naming one by one. */
  const [at, setAt] = useRemembered(`naming:${shootId}`, 0)
  /** Cards just finished with, folding away. */
  const [leaving, setLeaving] = useState<Set<number>>(new Set())
  const list = useRef<HTMLDivElement>(null)

  // Names that can be picked as well as typed: people already named, then the roster.
  const rosterNames = useMemo(() => (roster.data ?? []).flatMap(r => { const name = r.playerName || r.ign; return name ? [{ name, team: r.team || null }] : [] }), [roster.data])
  const known: Known = useMemo(() => {
    const byName: Known = new Map()
    for (const p of people.data ?? []) byName.set(p.name.trim().toLowerCase(), { name: p.name, team: p.team || null })
    for (const r of rosterNames) if (!byName.has(r.name.trim().toLowerCase())) byName.set(r.name.trim().toLowerCase(), r)
    return byName
  }, [people.data, rosterNames])
  const personTag = useMemo(() => {
    const tags = taxonomy.data ?? []
    return tags.find(t => /^(player|players|person|people|name|names|talent|athlete|member|artist)$/i.test(t.name))?.name ?? 'Player'
  }, [taxonomy.data])

  const summary = useMemo(() => summariseFaces(clusters.data ?? []), [clusters.data])
  const status = nameStatus(summary)
  const left = summary.unnamed.length
  const place = Math.min(at, Math.max(0, left - 1))

  const finish = async () => {
    setContinuing(true)
    try {
      // Albums are built from who is named, so rebuild them once, now that naming is done.
      await api.regenerateAlbums(shootId)
      await queryClient.invalidateQueries({ queryKey: ['albums'] })
    } catch (error) {
      pushNotice({ level: 'error', message: String(error) })
    } finally {
      setContinuing(false)
      onContinue()
    }
  }

  /** Folds the card away, moves to the next one, then reads the lists again. */
  const done = (clusterId: number) => {
    const cards = [...(list.current?.querySelectorAll<HTMLElement>('[data-cluster]') ?? [])]
    const index = cards.findIndex(card => Number(card.dataset.cluster) === clusterId)
    const next = cards[index + 1] ?? cards[index - 1]
    next?.querySelector('input')?.focus({ preventScroll: true })
    next?.scrollIntoView({ block: 'nearest' })
    setLeaving(current => new Set(current).add(clusterId))
    window.setTimeout(() => {
      void Promise.all([['clusters'], ['people'], TAG_KEYS.tags, ['assetTags'], ['shoots']].map(queryKey => queryClient.invalidateQueries({ queryKey }))).then(() => {
        setLeaving(current => { const rest = new Set(current); rest.delete(clusterId); return rest })
      })
    }, LEAVING_MS)
  }

  if (clusters.isPending) return <div className="pw-face-list" role="status" aria-label="Looking for faces…">{[0, 1, 2].map(i => <div key={i} className="card pw-face-card"><span className="skeleton pw-face-hero" /><span className="skeleton pw-face-wait" /></div>)}</div>
  if (clusters.isError) return <p role="alert" className="pw-error">Faces could not be loaded. <button onClick={() => void clusters.refetch()}>Retry</button></p>

  const shared = { known, people: people.data ?? [], roster: rosterNames, personTag }
  const card = (cluster: ClusterSummary, big = false) => <FaceCard key={cluster.id} cluster={cluster} big={big} leaving={leaving.has(cluster.id)} {...shared}
    onNamed={person => {
      pushNotice({ level: 'success', message: `Named ${person.name}. Their photos now form a group.`, to: `#/people/${person.id}` })
      done(cluster.id)
    }}
    onIgnored={() => done(cluster.id)} />

  return <section className="pw-name-faces" aria-label="Name faces">
    {status === 'none' && <div className="empty-state pw-empty"><h2>No faces were found</h2><p>Nothing in this folder needed a name. You can still go on to groups.</p></div>}
    {status !== 'none' && <header className="pw-naming-head">
      <div>
        <strong className="pw-naming-left">{left === 0 ? 'Everyone is named' : `${left} ${left === 1 ? 'person' : 'people'} to name`}</strong>
        <span className="pw-naming-ticks" role="img" aria-label={`${summary.done} of ${summary.total} named`}>{Array.from({ length: Math.min(summary.total, 60) }, (_, i) => <i key={i} className={i < Math.round((summary.done / summary.total) * Math.min(summary.total, 60)) ? 'on' : undefined} />)}</span>
        <span className="pw-naming-count">{summary.done} / {summary.total}</span>
      </div>
      {left > 0 && <div className="pw-segment" role="group" aria-label="How to name">
        <button type="button" aria-pressed={mode === 'all'} onClick={() => setMode('all')}>All</button>
        <button type="button" aria-pressed={mode === 'one'} onClick={() => setMode('one')}>One by one</button>
      </div>}
      <button className="primary" disabled={continuing} onClick={() => void finish()}>{continuing ? 'Forming groups…' : 'Continue to groups'}</button>
    </header>}
    {left > 0 && mode === 'all' && <>
      <p className="pw-help">Each row is one person, whichever photos they appear in. Type a name and press Enter, or pick someone already named. The next person comes up by itself.</p>
      <div className="pw-face-list" ref={list}>{summary.unnamed.map(cluster => card(cluster))}</div>
    </>}
    {left > 0 && mode === 'one' && <OneByOne left={left} place={place} onPlace={setAt}>{card(summary.unnamed[place]!, true)}</OneByOne>}
    {summary.people.length > 0 && <>
      <h2 className="pw-section-heading">Named</h2>
      <ul className="pw-named-faces">{summary.people.map(person => <NamedFace key={person.personId} person={person} />)}</ul>
    </>}
  </section>
}

/** One person at a time, for getting through a long list without touching the mouse. */
function OneByOne({ left, place, onPlace, children }: { left: number; place: number; onPlace: (place: number) => void; children: React.ReactNode }) {
  const step = (by: number) => onPlace((place + by + left) % left)
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!event.ctrlKey || (event.key !== 'ArrowRight' && event.key !== 'ArrowLeft') || document.querySelector('dialog[open], .viewer-backdrop')) return
      event.preventDefault()
      step(event.key === 'ArrowRight' ? 1 : -1)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  })
  return <div className="pw-one-by-one">
    {children}
    <div className="pw-one-steps">
      <button type="button" disabled={left < 2} onClick={() => step(-1)}>Previous</button>
      <span>{place + 1} of {left}</span>
      <button type="button" disabled={left < 2} onClick={() => step(1)}>Skip for now</button>
      <span className="pw-keys"><kbd>Enter</kbd> save <kbd>Ctrl</kbd><kbd>→</kbd> skip</span>
    </div>
  </div>
}

function FaceCard({ cluster, big, leaving, known, people, roster, personTag, onNamed, onIgnored }: {
  cluster: ClusterSummary
  big: boolean
  leaving: boolean
  known: Known
  people: PersonSummary[]
  roster: Array<{ name: string; team: string | null }>
  personTag: string
  onNamed: (person: { id: number; name: string }) => void
  onIgnored: () => void
}) {
  const [all, setAll] = useState(false)
  // A half-typed name is still there after looking at something else.
  const [name, setName] = useRemembered(`name:${cluster.id}`, '')
  const [error, setError] = useState('')
  const input = useRef<HTMLInputElement>(null)
  const openViewer = useUi(s => s.openViewer)
  const first = big ? 23 : 8
  const faces = useQuery({ queryKey: ['faces', 'cluster', cluster.id, all ? 'all' : first], queryFn: () => api.listFaces({ clusterId: cluster.id, limit: all ? 300 : first }), staleTime: 60_000 })
  const shown = faces.data ?? []
  const [picked, setPicked] = useState(0)
  const hero = shown[Math.min(picked, shown.length - 1)]
  const existing = known.get(name.trim().toLowerCase())
  const look = (mediaId: number) => openViewer(mediaId, true, [...new Set(shown.map(f => f.mediaId))])

  const nameIt = useMutation({
    mutationFn: async (typed: string) => {
      const person = await api.nameCluster(cluster.id, typed, known.get(typed.toLowerCase())?.team ?? null)
      // The name joins the person tag too, so tag filters and smart collections see this person.
      try {
        await api.assignGroupTag('cluster', cluster.id, clusterTagKey(cluster), personTag, typed)
      } catch (e) {
        console.warn('could not tag the group with the person name', e)
      }
      return person
    },
    onSuccess: person => { setName(''); onNamed(person) },
    onError: e => { setError(String(e)); input.current?.focus() },
  })
  const ignore = useMutation({ mutationFn: () => api.ignoreCluster(cluster.id), onSuccess: onIgnored, onError: e => setError(String(e)) })
  const save = (typed: string) => { if (typed.trim() && !nameIt.isPending && !leaving) { setError(''); nameIt.mutate(typed.trim()) } }

  return <div className={`pw-face-fold${leaving ? ' leaving' : ''}`} data-cluster={cluster.id}><div className={`card pw-face-card${big ? ' big' : ''}`}>
    <button type="button" className="pw-face-hero" disabled={!hero} title="See the whole photo" aria-label={hero ? `Open ${hero.mediaFilename}` : undefined} onClick={() => hero && look(hero.mediaId)}>{hero && <FaceCrop key={hero.id} mediaId={hero.mediaId} bbox={hero.bbox} frameTime={hero.frameTime} />}</button>
    <div className="pw-face-about">
      <NamePicker value={name} onChange={setName} onCommit={save} people={people} roster={roster} disabled={nameIt.isPending || ignore.isPending} label={`Name for ${cluster.label}`} inputRef={input} autoFocus={big} />
      <div className="pw-face-actions">
        <button type="button" className="primary" disabled={!name.trim() || nameIt.isPending} onClick={() => save(name)}>{nameIt.isPending ? 'Saving…' : existing ? `Add to ${existing.name}` : 'Save name'}</button>
        <button type="button" className="quiet" disabled={ignore.isPending} onClick={async () => { if (await confirmAction('Set these faces aside? Use this for posters, screens and passers-by. They stop asking for a name, and the photos stay where they are.', 'Not a person to name', false)) ignore.mutate() }}>Not someone to name</button>
      </div>
      {error && <p role="alert" className="pw-error">{error}</p>}
    </div>
    <div className="pw-face-rest">
      <p className="pw-face-count">{cluster.faceCount} face{cluster.faceCount === 1 ? '' : 's'} · {cluster.mediaCount} photo{cluster.mediaCount === 1 ? '' : 's'}</p>
      <div className="face-sample-strip">{shown.map((face, i) => <button type="button" key={face.id} className={`face-sample${face.id === hero?.id ? ' on' : ''}`} title={`${face.mediaFilename} — click for the whole photo`} aria-label={`Open ${face.mediaFilename}`} onPointerEnter={() => setPicked(i)} onFocus={() => setPicked(i)} onClick={() => look(face.mediaId)}><FaceCrop mediaId={face.mediaId} bbox={face.bbox} frameTime={face.frameTime} /></button>)}
        {!all && cluster.faceCount > shown.length && shown.length > 0 && <button type="button" className="face-sample more" onClick={() => setAll(true)} aria-label={`Show all ${cluster.faceCount} faces`}>+{cluster.faceCount - shown.length}</button>}
      </div>
    </div>
  </div></div>
}

function NamedFace({ person }: { person: NamedPerson }) {
  return <li><button type="button" className="pw-named-face" title={`See all of ${person.name}'s photos`} onClick={() => go({ name: 'person', personId: person.personId })}>
    <Sample clusterId={person.cover.id} />
    <span><strong>{person.name}</strong><small>{person.faceCount} face{person.faceCount === 1 ? '' : 's'}</small></span>
  </button></li>
}

/** One face from the cluster, cropped to the face itself. Looked up per card, so only cards on screen cost a request. */
function Sample({ clusterId }: { clusterId: number }) {
  const face = useQuery({ queryKey: ['faces', 'cluster', clusterId, 'sample'], queryFn: () => api.listFaces({ clusterId, limit: 1 }), staleTime: 60_000 })
  const first = face.data?.[0]
  return <span className="person-face">{first && <FaceCrop mediaId={first.mediaId} bbox={first.bbox} frameTime={first.frameTime} />}</span>
}
