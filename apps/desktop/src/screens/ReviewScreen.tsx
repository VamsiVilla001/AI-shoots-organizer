/**
 * The Review workspace (§10): confidence-sorted face suggestions with accept /
 * reject / reassign / ignore, multi-select and bulk operations.
 */

import { useMemo, useRef, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import type { FaceAssignment, FaceWithContext } from '@skwad/shared-types'
import * as api from '../api'
import { formatConfidence, formatCount } from '../media'
import { FaceCrop } from '../components/FaceCrop'
import { Modal } from '../components/Modal'
import { PlayerNameField } from '../components/PlayerNameField'
import { Icon } from '../components/Icon'
import { useUi } from '../store'
import { needsCheck, opinionSummary, secondOpinion } from '../secondOpinion'

type Filter = 'suggested' | 'unassigned' | 'confirmed' | 'all'

export function ReviewScreen() {
  const shootId = useUi((s) => s.activeShootId)
  if (shootId === null) return <div className="empty-state">Open a shoot first.</div>
  return <ReviewBody shootId={shootId} />
}

function ReviewBody({ shootId }: { shootId: number }) {
  const [filter, setFilter] = useState<Filter>('suggested')
  const [selected, setSelected] = useState<Set<number>>(new Set())
  const [assigning, setAssigning] = useState(false)
  // Each face as it was when it was picked, for one that has since left the list.
  const picked = useRef(new Map<number, api.Seen>())
  const queryClient = useQueryClient()
  const pushNotice = useUi((s) => s.pushNotice)
  const openViewer = useUi((s) => s.openViewer)

  const faces = useQuery({
    queryKey: ['faces', shootId, filter],
    queryFn: () =>
      api.listFaces({
        shootId,
        assignment: filter === 'all' ? null : (filter as FaceAssignment),
        limit: 400,
      }),
  })

  const refresh = () => {
    setSelected(new Set())
    queryClient.invalidateQueries({ queryKey: ['faces'] })
    queryClient.invalidateQueries({ queryKey: ['people'] })
    queryClient.invalidateQueries({ queryKey: ['albums'] })
  }

  const chosen = () => {
    const shown = new Map((faces.data ?? []).map((f) => [f.id, f]))
    return [...selected].map((id) => shown.get(id) ?? picked.current.get(id) ?? { id })
  }

  const act = (fn: (chosen: api.Seen[]) => Promise<number>, doneWord: string) => {
    fn(chosen())
      .then((n) => {
        pushNotice({ level: 'success', message: `${n} face(s) ${doneWord}.` })
        setSelected(new Set())
        refresh()
      })
      .catch((e) => pushNotice({ level: 'error', message: String(e) }))
  }

  // Matches the second opinion doubts come first; otherwise the server's order stands.
  const visible = useMemo(() => [...(faces.data ?? [])].sort((a, b) => Number(needsCheck(b)) - Number(needsCheck(a))), [faces.data])
  // "Confirm All" applies to what is visible, not the selection, and a doubted match wants a look of its own.
  const sure = visible.filter((f) => f.assignment === 'suggested' && !needsCheck(f))
  const doubted = visible.filter(needsCheck).length
  const opinion = opinionSummary(visible)

  const confirmAll = useMutation({
    mutationFn: () => api.confirmFaces(sure),
    onError: (e) => pushNotice({ level: 'error', message: String(e) }),
    onSuccess: (n) => {
      pushNotice({ level: 'success', message: `${n} suggestion(s) confirmed.` })
      refresh()
    },
  })

  const toggle = (faceId: number) => {
    const face = faces.data?.find((f) => f.id === faceId)
    if (face) picked.current.set(faceId, face)
    setSelected((current) => {
      const next = new Set(current)
      if (next.has(faceId)) next.delete(faceId)
      else next.add(faceId)
      return next
    })
  }

  const confidenceRange = useMemo(() => {
    const values = visible
      .map((f) => f.recognitionConfidence)
      .filter((v): v is number => v != null)
    if (values.length === 0) return null
    return [Math.min(...values), Math.max(...values)] as const
  }, [visible])

  return (
    <>
      <div className="workspace-header">
        <h1>Review</h1>
        <div className="actions">
          {filter === 'suggested' && sure.length > 0 && (
            <button className="primary" onClick={() => confirmAll.mutate()}>
              Confirm All ({sure.length})
            </button>
          )}
        </div>
      </div>

      <div className="filter-bar">
        {(
          [
            ['suggested', 'Suggestions'],
            ['unassigned', 'Unknown'],
            ['confirmed', 'Confirmed'],
            ['all', 'Everything'],
          ] as Array<[Filter, string]>
        ).map(([value, label]) => (
          <button
            key={value}
            className={`small${filter === value ? ' primary' : ''}`}
            onClick={() => {
              setFilter(value)
              setSelected(new Set())
            }}
          >
            {label}
          </button>
        ))}
        {confidenceRange && (
          <span className="hint">
            Confidence range {formatConfidence(confidenceRange[0])}–
            {formatConfidence(confidenceRange[1])} · lowest first
          </span>
        )}
        {opinion && <span className="hint">{opinion}{filter === 'suggested' && doubted > 0 ? '. Confirm All leaves those for you.' : ''}</span>}
      </div>

      {visible.length === 0 && (
        <div className="empty-state">
          <div className="big">Nothing to review here</div>
          <div>Suggestions appear as recognition runs; unknown faces are grouped on the Albums screen.</div>
        </div>
      )}

      <div className="face-grid">
        {visible.map((face) => (
          <FaceCard
            key={face.id}
            face={face}
            selected={selected.has(face.id)}
            onToggle={() => toggle(face.id)}
            onOpen={() => openViewer(face.mediaId, false, [...new Set(visible.map(f => f.mediaId))])}
          />
        ))}
      </div>

      {selected.size > 0 && (
        <div className="selection-bar">
          <strong>{formatCount(selected.size)} selected</strong>
          <button className="small" onClick={() => act(api.confirmFaces, 'confirmed')}>
            Accept
          </button>
          <button className="small" onClick={() => act(api.rejectFaces, 'sent back to unknown')}>
            Wrong person
          </button>
          <button className="small" onClick={() => setAssigning(true)}>
            Assign to player…
          </button>
          <button className="small danger" onClick={() => act(api.ignoreFaces, 'ignored')}>
            Not a face
          </button>
          <button className="small" onClick={() => setSelected(new Set())}>
            Clear
          </button>
        </div>
      )}

      {assigning && (
        <AssignModal
          faces={chosen()}
          onDone={() => {
            setAssigning(false)
            refresh()
          }}
          onClose={() => setAssigning(false)}
        />
      )}
    </>
  )
}

function FaceCard(props: {
  face: FaceWithContext
  selected: boolean
  onToggle: () => void
  onOpen: () => void
}) {
  const { face } = props
  const opinion = secondOpinion(face)
  return (
    <div
      className={`face-card${props.selected ? ' selected' : ''}${opinion === 'check' ? ' doubted' : ''}`}
      role="button"
      tabIndex={0}
      aria-pressed={props.selected}
      onClick={props.onToggle}
      onKeyDown={(e) => {
        if (e.target !== e.currentTarget) return
        // Space selects, Enter looks at the photo, as in the media grid.
        if (e.key === ' ') { e.preventDefault(); props.onToggle() }
        if (e.key === 'Enter') { e.preventDefault(); props.onOpen() }
      }}
      title={`${face.mediaFilename}\nClick to select${opinion === 'check' ? `\nSecond opinion: ${Math.round((face.secondOpinion ?? 0) * 100)}% likely the same person` : ''}`}
    >
      <button type="button" className="face-card-preview" aria-label={`Preview ${face.mediaFilename}`} onClick={(e) => { e.stopPropagation(); props.onOpen() }}>View</button>
      <FaceCrop mediaId={face.mediaId} bbox={face.bbox} frameTime={face.frameTime} />
      <div className="meta">
        <span className="who">
          {face.personName ?? face.clusterLabel ?? 'Unknown'}
        </span>
        <span>{formatConfidence(face.recognitionConfidence)}</span>
      </div>
      {opinion && <div className={`opinion ${opinion}`}>{opinion === 'check' ? 'Check this one' : 'Not checked'}</div>}
    </div>
  )
}

/** Bulk "assign selected to player" (§10) — pick an existing player or type a new name. */
function AssignModal(props: { faces: api.Seen[]; onDone: () => void; onClose: () => void }) {
  // As they were when this opened: a refresh behind it must not pass for having seen them.
  const [faces] = useState(props.faces)
  const [name, setName] = useState('')
  // The team the roster matched, shown so the reviewer sees where this lands.
  const [team, setTeam] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const people = useQuery({ queryKey: ['people'], queryFn: () => api.listPeople(null) })
  const pushNotice = useUi((s) => s.pushNotice)

  const assign = useMutation({
    mutationFn: () => {
      const existing = people.data?.find((p) => p.name.toLowerCase() === name.trim().toLowerCase())
      return api.assignFaces(faces, existing?.id ?? null, existing ? null : name.trim())
    },
    onSuccess: (n) => {
      pushNotice({ level: 'success', message: `${n} face(s) assigned to ${name.trim()}.` })
      props.onDone()
    },
    onError: (e) => setError(String(e)),
  })

  return (
    <Modal title={`Assign ${faces.length} face(s)`} onClose={props.onClose}>
      <label className="field">
        <span>Player</span>
        <PlayerNameField
          autoFocus
          value={name}
          onChange={(next) => { setName(next); setTeam(null) }}
          onPick={(entry) => setTeam(entry.team)}
          knownNames={people.data?.map((p) => p.name) ?? []}
        />
      </label>
      {team && <div className="hint roster-hit"><Icon name="players" />On the roster for <strong>{team}</strong> — their media joins that team's group.</div>}
      <div className="hint">
        Assignments count as confirmed and become library samples, improving future recognition.
      </div>
      {error && <div style={{ color: 'var(--danger)', fontSize: 13 }}>{error}</div>}
      <div className="buttons">
        <button onClick={props.onClose}>Cancel</button>
        <button className="primary" disabled={!name.trim() || assign.isPending} onClick={() => assign.mutate()}>
          Assign
        </button>
      </div>
    </Modal>
  )
}
