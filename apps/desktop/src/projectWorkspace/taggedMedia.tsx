import { confirmAction } from '../components/ConfirmHost'
import { useEffect, useState, type CSSProperties, type MouseEvent, type ReactNode } from 'react'
import { useMutation, useQueries, useQuery, useQueryClient } from '@tanstack/react-query'
import type { Media, PersonSummary, TagSummary } from '@skwad/shared-types'
import * as api from '../api'
import { useUi } from '../store'
import { MediaBrowser } from './mediaBrowser'
import { PersonContextMenu } from './personContextMenu'
import { useTaxonomy } from '../components/TagPicker'
import { Icon } from '../components/Icon'
import { FaceCrop } from '../components/FaceCrop'
import { thumbUrl } from '../media'
import { PersonFace } from '../components/PersonFace'
import { Scrub } from '../components/Scrub'
import { MergePeople } from './mergePeople'
import { ViewToggle, type ViewLayout } from '../components/ViewToggle'
import { go, setQuery } from '../route'
import { usePreference, useQueryState, useRemembered } from '../routeHooks'

/** A person is on the page once for each folder they are in. */
const placeOf = (folderId: number, personId: number) => `${folderId}:${personId}`

/** The named people, folder by folder. The first folder is the one being looked at, and starts open. */
export function TaggedMedia({ folders, onCollect, onExport, actions }: { folders: Array<{ id: number; name: string }>; onCollect?: (media: Media[]) => void; onExport?: (folderId: number, personIds: number[]) => void; /** Buttons for the end of the toolbar. */ actions?: ReactNode }) {
  const [search, setSearch] = useQueryState('s', '')
  const [layout, setLayout] = usePreference<ViewLayout>('layout.people', 'tiles')
  const [tile, setTile] = usePreference('tile.people', '180')
  const [merging, setMerging] = useState<[PersonSummary, PersonSummary] | null>(null)
  /** The card being dragged, and the one it is over. */
  const [dragging, setDragging] = useState<string | null>(null)
  const [over, setOver] = useState<string | null>(null)
  const [openFolders, setOpenFolders] = useRemembered<Set<number>>(`open-folders:${folders[0]?.id}`, new Set(folders.slice(0, 1).map(folder => folder.id)))
  const mergePair = (first: number | undefined, second: number | undefined) => {
    const pair = [first, second].map(id => people.data?.find(item => item.id === id))
    if (pair[0] && pair[1] && pair[0].id !== pair[1].id) setMerging([pair[0], pair[1]])
  }
  const taxonomy = useTaxonomy()
  const [addingId, setAddingId] = useState<number | null>(null)
  const [error, setError] = useState('')
  const [menu, setMenu] = useState<{ person: PersonSummary; x: number; y: number } | null>(null)
  const [selected, setSelected] = useRemembered<Set<string>>('selected-people', new Set())
  const chosen = [...selected].map(place => place.split(':').map(Number) as [number, number])
  const chosenIds = [...new Set(chosen.map(([, personId]) => personId))]
  const chosenFolders = [...new Set(chosen.map(([folderId]) => folderId))]
  const queryClient = useQueryClient()
  const pushNotice = useUi(s => s.pushNotice)
  const people = useQuery({ queryKey: ['people', null], queryFn: () => api.listPeople(null) })
  const inFolders = useQueries({ queries: folders.map(folder => ({ queryKey: ['people', folder.id], queryFn: () => api.listPeople(folder.id) })) })
  const openMenu = (item: PersonSummary, event: MouseEvent) => { event.preventDefault(); setMenu({ person: item, x: event.clientX, y: event.clientY }) }
  const openPerson = (folderId: number, id: number) => go({ name: 'person', personId: id }, { query: { in: String(folderId) } })
  const toggleSelected = (place: string) => setSelected(current => {
    const next = new Set(current)
    if (next.has(place)) next.delete(place); else next.add(place)
    return next
  })
  const exitSelecting = () => setSelected(new Set())
  /** Deleting is for the person, not for one folder of theirs. */
  const elsewhere = (ids: number[]) => (ids.some(id => (people.data?.find(item => item.id === id)?.shootCount ?? 0) > 1) ? ' This is for every folder they are in.' : '')
  const deleteSelected = useMutation({
    mutationFn: async () => {
      const byId = new Map((people.data ?? []).map(item => [item.id, item]))
      for (const id of chosenIds) await api.deletePerson(byId.get(id) ?? { id })
    },
    onSuccess: () => {
      pushNotice({ level: 'success', message: `Deleted ${chosenIds.length} ${chosenIds.length === 1 ? 'person' : 'people'}.` })
      void queryClient.invalidateQueries({ queryKey: ['people'] })
      exitSelecting()
    },
    onError: (e: unknown) => pushNotice({ level: 'error', message: String(e) }),
  })
  // One row's own bin, beside its Add button — the same delete as the bar.
  const deleteOne = useMutation({
    mutationFn: (item: PersonSummary) => api.deletePerson(item),
    onSuccess: (_result, item) => {
      pushNotice({ level: 'success', message: `Deleted “${item.name}”.` })
      void queryClient.invalidateQueries({ queryKey: ['people'] })
      setSelected(current => new Set([...current].filter(place => !place.endsWith(`:${item.id}`))))
    },
    onError: (e: unknown) => pushNotice({ level: 'error', message: String(e) }),
  })
  const query = search.trim().toLocaleLowerCase()
  const sections = folders.map((folder, i) => {
    const named = (inFolders[i]?.data ?? []).filter(item => item.mediaCount > 0)
    return { folder, state: inFolders[i]!, named, visible: named.filter(item => !query || item.name.toLocaleLowerCase().includes(query) || item.team?.toLocaleLowerCase().includes(query)) }
  })
  const distinct = (lists: PersonSummary[][]) => new Set(lists.flat().map(item => item.id)).size
  const total = distinct(sections.map(section => section.named)), found = distinct(sections.map(section => section.visible))
  // A search looks in every folder, and shows only those with somebody in them.
  const shown = query ? sections.filter(section => section.visible.length > 0) : sections
  const toggleFolder = (id: number) => setOpenFolders(current => { const next = new Set(current); if (next.has(id)) next.delete(id); else next.add(id); return next })

  const cards = (folderId: number, list: PersonSummary[]) => <div className="person-cards" style={{ '--tile': `${tile}px` } as CSSProperties}>{list.map(item => {
    const place = placeOf(folderId, item.id)
    return <PersonCard key={item.id} person={item} folderId={folderId} selected={selected.has(place)} selecting={selected.size > 0} dragging={dragging === place} over={over === place && dragging !== null && !dragging.endsWith(`:${item.id}`)}
      onToggle={() => toggleSelected(place)} onOpen={() => openPerson(folderId, item.id)} onMenu={event => openMenu(item, event)}
      onDrag={on => setDragging(on ? place : null)} onOver={on => setOver(on ? place : null)} onDrop={() => { if (dragging !== null) mergePair(Number(dragging.split(':')[1]), item.id); setDragging(null); setOver(null) }} />
  })}</div>
  const rows = (folderId: number, list: PersonSummary[]) => {
    const places = list.map(item => placeOf(folderId, item.id)), ticked = places.filter(place => selected.has(place)).length, all = ticked === places.length
    return <div className="pw-tag-list">
      <div className="pw-tag-row pw-tag-header"><input type="checkbox" aria-label={all ? 'Clear selection' : 'Select all people'} checked={all} ref={input => { if (input) input.indeterminate = ticked > 0 && !all }} onChange={() => setSelected(current => new Set(all ? [...current].filter(place => !places.includes(place)) : [...current, ...places]))} /><div className="pw-tag-open pw-tag-header-cells"><span>Person</span><span>Files</span><span>Folders</span></div><span className="pw-tag-header-actions">{all ? 'All selected' : ticked > 0 ? `${ticked} selected` : 'Select all'}</span></div>
      {list.map(item => <div className={`pw-tag-row${selected.has(placeOf(folderId, item.id)) ? ' selected' : ''}`} key={item.id} onContextMenu={event => openMenu(item, event)}><input type="checkbox" aria-label={`Select ${item.name}`} checked={selected.has(placeOf(folderId, item.id))} onChange={() => toggleSelected(placeOf(folderId, item.id))} /><PersonThumbs person={item} folderId={folderId} /><button className="pw-tag-open pw-person-open" title={`Open ${item.name}`} onClick={() => openPerson(folderId, item.id)}><span><strong>{item.name}</strong><small>{item.team || 'No team'}</small></span><span>{item.mediaCount} files</span><span>{item.shootCount} folder{item.shootCount === 1 ? '' : 's'}</span></button>{onCollect && <button disabled={addingId !== null || item.mediaCount === 0} onClick={async () => {
      setAddingId(item.id); setError('')
      try {
        const tagged = await loadTaggedMedia(item.id)
        if (tagged.length === 0) throw new Error('No tagged media is available for this person yet.')
        onCollect(tagged)
      } catch (caught) { setError(String(caught)) } finally { setAddingId(null) }
    }}>{addingId === item.id ? 'Loading…' : 'Add to collection'}</button>}<button className="pw-tag-delete" aria-label={`Delete ${item.name}`} title={`Delete “${item.name}”`} disabled={deleteOne.isPending} onClick={async () => { if (await confirmAction(`Delete “${item.name}”? Their name and what SKWAD learned about their face are removed. The photos and videos stay.${elsewhere([item.id])}`, 'Delete')) deleteOne.mutate(item) }}><Icon name="remove" /></button></div>)}</div>
  }
  return <>
    <div className="pw-toolbar"><label className="pw-search"><span className="sr-only">Search people</span><input type="search" placeholder="Search people, teams or tag values…" value={search} onChange={event => setSearch(event.target.value)} /></label><span>{query ? `${found} of ${total} people` : `${total} people`}</span><ViewToggle value={layout} onChange={setLayout} size={Number(tile)} onSize={next => setTile(String(next))} />{actions}</div>
    <p className="pw-help">{layout === 'tiles' ? 'Sweep across a card to flip through their photos, and click to open them all. The same person twice? Drag one card onto the other.' : 'Click a photo to preview it, or a name to see all of theirs. Tick the boxes to export several people at once.'}</p>
    {error && <p role="alert" className="pw-error">{error}</p>}
    {shown.map(({ folder, state, named, visible }) => {
      const open = query !== '' || folders.length === 1 || openFolders.has(folder.id)
      return <section className="people-folder" key={folder.id} aria-label={folder.name}>
        {folders.length > 1 && <h2><button type="button" className="people-folder-head" aria-expanded={open} disabled={query !== ''} onClick={() => toggleFolder(folder.id)}><Icon name="next" /><strong>{folder.name}</strong><span>{state.isPending ? '…' : named.length === 0 ? 'nobody named yet' : `${visible.length} ${visible.length === 1 ? 'person' : 'people'}`}</span></button></h2>}
        {open && (state.isPending ? <div className="person-cards" role="status" aria-label="Loading people…" style={{ '--tile': `${tile}px` } as CSSProperties}>{Array.from({ length: 8 }, (_, i) => <span key={i} className="skeleton person-wait" />)}</div>
          : state.isError ? <div className="empty-state pw-empty"><h2>Couldn’t load people</h2><button onClick={() => void state.refetch()}>Try again</button></div>
          : visible.length === 0 ? <div className="empty-state pw-empty"><h2>Nobody is named in this folder yet</h2><p>Name someone under Name faces, and their photos and videos gather here.</p><button onClick={() => go({ name: 'tag', shootId: folder.id, step: 'faces' })}>Name faces</button></div>
          : layout === 'tiles' ? cards(folder.id, visible) : rows(folder.id, visible))}
      </section>
    })}
    {query && shown.length === 0 && <div className="empty-state pw-empty"><h2>Nobody matches that</h2><p>Try another person or team name.</p><button onClick={() => setSearch('')}>Clear search</button></div>}
    {chosenIds.length > 0 && <div className="pw-selection"><strong>{chosenIds.length} selected</strong><button onClick={() => setSelected(new Set(sections.filter(section => chosenFolders.includes(section.folder.id)).flatMap(section => section.visible.map(item => placeOf(section.folder.id, item.id)))))}>Select all</button><button onClick={exitSelecting}>Clear</button>
      {chosenIds.length === 2 && <button onClick={() => mergePair(chosenIds[0], chosenIds[1])}>Same person</button>}
      {onExport && chosenFolders.length > 1 && <span className="hint">Export one folder at a time</span>}
      {onExport && <button className="primary" disabled={chosenFolders.length > 1} onClick={() => onExport(chosenFolders[0]!, chosenIds)}>Export selected</button>}<button className="danger" disabled={deleteSelected.isPending} onClick={async () => {
        if (await confirmAction(`Delete ${chosenIds.length} ${chosenIds.length === 1 ? 'person' : 'people'}? Their name${chosenIds.length === 1 ? '' : 's'} and what SKWAD learned about their face${chosenIds.length === 1 ? '' : 's'} are removed. The photos and videos stay.${elsewhere(chosenIds)}`, 'Delete')) deleteSelected.mutate()
      }}>{deleteSelected.isPending ? 'Deleting…' : 'Delete selected'}</button></div>}
    <TaxonomyTagList tags={taxonomy.data ?? []} search={search} onOpen={(tag, value) => go({ name: 'tagged', tag, value })} onCollect={onCollect && (async (tag, value) => {
      setError('')
      try {
        await api.propagateGroupTags(null).catch(() => 0)
        const tagged = await api.mediaWithTag(tag, value)
        if (tagged.length === 0) throw new Error(`No files carry ${tag}: ${value} yet. Tag a group on Auto tags, or files in the media library, first.`)
        useUi.getState().setPendingCollectionTag({ tag, value })
        onCollect(tagged)
      } catch (caught) { setError(String(caught)) }
    })} />
    {merging && <MergePeople people={merging} onClose={() => setMerging(null)} onMerged={() => { setMerging(null); exitSelecting() }} />}
    {menu && <PersonContextMenu person={menu.person} all={people.data ?? []} x={menu.x} y={menu.y} onClose={() => setMenu(null)} onOpen={() => go({ name: 'person', personId: menu.person.id })} />}
  </>
}

/** One person's files. Reached from Groups, a face in the preview, or search. */
export function PersonMedia({ personId, onBack }: { personId: number; onBack: () => void }) {
  const people = useQuery({ queryKey: ['people', null], queryFn: () => api.listPeople(null) })
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null)
  // Opened from a folder: the files of that folder, with all of them a click away.
  const [from] = useQueryState('in', '')
  const [show] = useQueryState('show', 'folder')
  const folderId = Number(from) || null
  const shoots = useQuery({ queryKey: ['shoots'], queryFn: api.listShoots, enabled: folderId !== null })
  const inFolder = useQuery({ queryKey: ['people', folderId], queryFn: () => api.listPeople(folderId), enabled: folderId !== null })
  const folder = shoots.data?.find(item => item.id === folderId)
  const here = inFolder.data?.find(item => item.id === personId)?.mediaCount ?? 0
  const person = people.data?.find(item => item.id === personId)
  if (people.isPending || (folderId !== null && (shoots.isPending || inFolder.isPending))) return <p role="status" className="pw-loading">Loading…</p>
  if (!person) return <div className="empty-state pw-empty"><h2>That person is no longer here</h2><p>The profile may have been deleted or merged.</p><button className="primary" onClick={onBack}>Back</button></div>
  const choice = folder && here > 0 && person.shootCount > 1
  const limit = choice && show !== 'all' ? folder : null
  return <>
    <nav className="pw-breadcrumb" aria-label="Breadcrumb"><button onClick={onBack}>‹ Back</button><span>/</span><span aria-current="page">{person.name}</span></nav>
    <header className="person-head">
      <PersonFace personId={person.id} name={person.name} padding={0.5} />
      <div><h1>{person.name}</h1><p>{person.team || 'No team'}<span>{person.mediaCount} file{person.mediaCount === 1 ? '' : 's'}</span><span>{person.shootCount} folder{person.shootCount === 1 ? '' : 's'}</span></p></div>
      <button type="button" aria-haspopup="menu" onClick={event => { const box = event.currentTarget.getBoundingClientRect(); setMenu({ x: box.right - 220, y: box.bottom + 4 }) }}>Rename, merge…</button>
    </header>
    {choice && <div className="pw-segment person-where" role="group" aria-label="Which folders">
      <button type="button" aria-pressed={limit !== null} onClick={() => setQuery({ show: null, from: null })}>{folder.name}<span>{here}</span></button>
      <button type="button" aria-pressed={limit === null} onClick={() => setQuery({ show: 'all', from: null })}>All folders<span>{person.mediaCount}</span></button>
    </div>}
    <MediaBrowser key={`${person.id}:${limit?.id}`} personId={person.id} shootId={limit?.id} />
    {menu && <PersonContextMenu person={person} all={people.data ?? []} x={menu.x} y={menu.y} onClose={() => setMenu(null)} />}
  </>
}

/** Everything carrying one taxonomy value, across every folder. */
export function TagMedia({ tag, value, onBack }: { tag: string; value: string; onBack: () => void }) {
  const queryClient = useQueryClient()
  // Group tags reach their files first, so the list is never empty for a value that is on a group.
  const propagated = useQuery({ queryKey: ['propagateGroupTags', tag, value], queryFn: () => api.propagateGroupTags(null), staleTime: 0 })
  useEffect(() => { if (propagated.data && propagated.data > 0) void queryClient.invalidateQueries({ queryKey: ['media'] }) }, [propagated.data, queryClient])
  return <>
    <nav className="pw-breadcrumb" aria-label="Breadcrumb"><button onClick={onBack}>‹ Back</button><span>/</span><span aria-current="page">{tag}: {value}</span></nav>
    <div className="pw-tag-heading"><div><span className="pw-eyebrow">Taxonomy tag</span><h1 className="pw-page-title">{value}</h1><p>{tag} · every file carrying this value, across all folders</p></div></div>
    <MediaBrowser key={`${tag}|${value}`} fixedTag={{ tag, value }} />
  </>
}

/** One person as a card: their face, and their photos under the pointer. */
function PersonCard({ person, folderId, selected, selecting, dragging, over, onToggle, onOpen, onMenu, onDrag, onOver, onDrop }: {
  person: PersonSummary; folderId: number; selected: boolean; selecting: boolean; dragging: boolean; over: boolean
  onToggle: () => void; onOpen: () => void; onMenu: (event: MouseEvent) => void
  onDrag: (on: boolean) => void; onOver: (on: boolean) => void; onDrop: () => void
}) {
  const [near, setNear] = useState(false)
  const media = useQuery({ queryKey: ['person-thumbs', person.id, folderId], queryFn: () => api.listMedia({ personId: person.id, shootId: folderId, offset: 0, limit: 100 }), staleTime: 60_000, enabled: near })
  return <div className={`person-card${selected ? ' selected' : ''}${selecting ? ' selecting' : ''}${dragging ? ' dragging' : ''}${over ? ' over' : ''}`} onContextMenu={onMenu} draggable
    onDragStart={event => { event.dataTransfer.setData('text/plain', person.name); event.dataTransfer.effectAllowed = 'move'; onDrag(true) }}
    onDragEnd={() => { onDrag(false); onOver(false) }}
    onDragOver={event => { event.preventDefault(); if (!over) onOver(true) }}
    onDragLeave={event => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) onOver(false) }}
    onDrop={event => { event.preventDefault(); onDrop() }}>
    <input type="checkbox" aria-label={`Select ${person.name}`} checked={selected} onChange={onToggle} />
    <button type="button" className="person-card-open" title={`Open ${person.name}`} onClick={onOpen}>
      <Scrub ids={(media.data ?? []).map(item => item.id)} onNear={() => setNear(true)}><PersonFace personId={person.id} folderId={folderId} name={person.name} padding={0.5} /></Scrub>
      <span className="person-card-text"><strong>{person.name}</strong><small>{person.team || 'No team'}</small></span>
      <span className="person-card-count">{person.mediaCount} file{person.mediaCount === 1 ? '' : 's'}</span>
    </button>
    {over && <span className="person-card-drop">Same person?</span>}
  </div>
}

/** A face to say who it is, then a few of the photos and videos they are in. Each previews. */
function PersonThumbs({ person, folderId }: { person: PersonSummary; folderId: number }) {
  const faces = useQuery({ queryKey: ['person-face', person.id, folderId], queryFn: () => api.listFaces({ personId: person.id, shootId: folderId, limit: 1 }), staleTime: 60_000 })
  // More than the four shown, so the preview's arrows can go on through them.
  const media = useQuery({ queryKey: ['person-thumbs', person.id, folderId], queryFn: () => api.listMedia({ personId: person.id, shootId: folderId, offset: 0, limit: 100 }), staleTime: 60_000 })
  const openViewer = useUi(s => s.openViewer)
  const face = faces.data?.[0]
  const ids = (media.data ?? []).map(item => item.id)
  const preview = (mediaId: number) => openViewer(mediaId, true, ids.includes(mediaId) ? ids : [mediaId, ...ids])
  return <span className="pw-tag-thumbs">
    <button type="button" className="pw-thumb pw-tag-avatar" disabled={!face} aria-label={`Preview ${person.name}'s face photo`} onClick={() => { if (face) preview(face.mediaId) }}>{face && <FaceCrop mediaId={face.mediaId} bbox={face.bbox} frameTime={face.frameTime} />}</button>
    {(media.data ?? []).slice(0, 4).map(item => <button type="button" key={item.id} className="pw-thumb pw-thumb-photo" title={item.filename} aria-label={`Preview ${item.filename}`} onClick={() => preview(item.id)}><img src={thumbUrl(item.id)} alt="" loading="lazy" /></button>)}
  </span>
}

export async function loadTaggedMedia(personId: number) {
  const result: Media[] = []
  const pageSize = 500
  for (let offset = 0; offset < 10_000; offset += pageSize) {
    const page = await api.listMedia({ personId, offset, limit: pageSize })
    result.push(...page)
    if (page.length < pageSize) break
  }
  return result
}

/**
 * The taxonomy as tagged media: every tag value that is on at least one
 * file, with how many, beside the people. The values themselves come from
 * the imported list; what appears here is which of them have been used.
 */
function TaxonomyTagList({ tags, search, onOpen, onCollect }: { tags: TagSummary[]; search: string; onOpen: (tag: string, value: string) => void; onCollect?: (tag: string, value: string) => Promise<void> }) {
  const [busy, setBusy] = useState<string | null>(null)
  const query = search.trim().toLocaleLowerCase()
  const rows = tags.flatMap(tag => tag.values.map(value => ({ tag: tag.name, value: value.value, uses: value.uses })))
    .filter(row => row.uses > 0)
    .filter(row => !query || row.tag.toLocaleLowerCase().includes(query) || row.value.toLocaleLowerCase().includes(query))
    .sort((a, b) => a.tag.localeCompare(b.tag) || a.value.localeCompare(b.value))
  const unused = tags.reduce((n, tag) => n + tag.values.filter(value => value.uses === 0).length, 0)
  if (tags.length === 0) return null
  return <section className="pw-taxonomy-tagged" aria-labelledby="taxonomy-tagged">
    <h2 id="taxonomy-tagged" className="pw-section-heading">Taxonomy tags</h2>
    <p className="pw-help">Values from your imported tag list that are on media — tagged on Auto tags groups or on files directly. Open one to see everything carrying it.{unused > 0 && ` ${unused} value${unused === 1 ? '' : 's'} in the list ${unused === 1 ? 'is' : 'are'} not on any media yet.`}</p>
    {rows.length === 0 ? <div className="pw-empty"><h2>{query ? 'No matching tag values' : 'No taxonomy tags on media yet'}</h2><p>{query ? 'Try another tag or value.' : 'Tag a group on Auto tags, or select files in the media library and use Tag selected.'}</p></div> : <div className="pw-tag-list">{rows.map(row => <div className="pw-tag-row" key={`${row.tag}\u0000${row.value}`}><button className="pw-tag-open" onClick={() => onOpen(row.tag, row.value)}><span><strong>{row.value}</strong><small>{row.tag}</small></span><span>{row.uses} file{row.uses === 1 ? '' : 's'}</span><span>Open tagged media</span></button>{onCollect && <button disabled={busy === `${row.tag}\u0000${row.value}`} onClick={async () => { setBusy(`${row.tag}\u0000${row.value}`); try { await onCollect(row.tag, row.value) } finally { setBusy(null) } }}>{busy === `${row.tag}\u0000${row.value}` ? 'Loading…' : 'Add to collection'}</button>}</div>)}</div>}
  </section>
}
