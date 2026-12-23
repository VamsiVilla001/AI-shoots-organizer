/**
 * Naming one face by clicking it, then gathering that person's known media.
 *
 * A photo with five people in it has five answers to "who is this?", so the
 * question has to be asked about a *face*, not about the file. Clicking a box in
 * the viewer opens this next to it. The face's cluster is assigned to that
 * player, albums catch up, and their media is gathered into a named group.
 */

import { useEffect, useRef, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import type { Face } from '@skwad/shared-types'
import * as api from '../api'
import { useUi } from '../store'
import { FaceCrop } from './FaceCrop'
import { NamePicker } from './NamePicker'

export function FaceTagger(props: {
  face: Face
  /** Current name, when the face already has one. */
  currentName: string | null
  mediaId: number
  onClose: () => void
  /** Named: the viewer goes on to the next face without one. */
  onNamed: () => void
  /** Asked for by the person, so the field takes the keyboard. Otherwise it waits beside the picture. */
  focus: boolean
  /** Others in the picture still without a name, after this one. */
  more: number
}) {
  const [name, setName] = useState(props.currentName ?? '')
  const [error, setError] = useState<string | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)
  const queryClient = useQueryClient()
  const pushNotice = useUi((s) => s.pushNotice)

  const people = useQuery({ queryKey: ['people'], queryFn: () => api.listPeople(null) })

  // The face as it was when this opened: a refresh behind it must not pass for having seen it.
  const [seen] = useState(props.face)

  useEffect(() => {
    if (!props.focus) return
    inputRef.current?.focus()
    inputRef.current?.select()
  }, [props.focus])

  const refresh = async () => {
    // The face changed, so every derived view of it is stale: albums are
    // regenerated from assignments, and the group chips read membership.
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ['media-faces', props.mediaId] }),
      queryClient.invalidateQueries({ queryKey: ['video-timelines', props.mediaId] }),
      queryClient.invalidateQueries({ queryKey: ['media-item', props.mediaId] }),
      queryClient.invalidateQueries({ queryKey: ['faces'] }),
      queryClient.invalidateQueries({ queryKey: ['people'] }),
      queryClient.invalidateQueries({ queryKey: ['clusters'] }),
      queryClient.invalidateQueries({ queryKey: ['albums'] }),
      queryClient.invalidateQueries({ queryKey: ['groups'] }),
      queryClient.invalidateQueries({ queryKey: ['groupStats'] }),
      queryClient.invalidateQueries({ queryKey: ['groupLinks'] }),
      queryClient.invalidateQueries({ queryKey: ['media'] }),
    ])
  }

  /** Names the face's person and gathers every known appearance into a group. */
  const tag = useMutation({
    mutationFn: (chosen: string) => {
      const trimmed = chosen.trim()
      if (!trimmed) throw new Error('type or choose a name first')
      return api.nameFace(seen, trimmed)
    },
    onSuccess: async (result) => {
      await refresh()
      const newMatches =
        result.matchesFound > 0
          ? `, including ${result.matchesFound} new face match${result.matchesFound === 1 ? '' : 'es'}`
          : ''
      pushNotice({
        level: 'success',
        message:
          result.filesAdded > 0
            ? `${result.person.name}: ${result.filesAdded} file(s) gathered into their group${newMatches}.`
            : `${result.person.name} named. Their group already contains every known appearance.`,
      })
      props.onNamed()
    },
    onError: (e) => setError(String(e instanceof Error ? e.message : e)),
  })

  /** "Wrong person" — back to the unknown pool, keeping the detection. */
  const clear = useMutation({
    mutationFn: () => api.rejectFaces([seen]),
    onSuccess: async () => {
      await refresh()
      pushNotice({ level: 'success', message: 'Tag removed.' })
      props.onClose()
    },
    onError: (e) => setError(String(e instanceof Error ? e.message : e)),
  })

  /** Not a face at all: a poster, a reflection, a blur. */
  const notAFace = useMutation({
    mutationFn: () => api.ignoreFaces([seen]),
    onSuccess: async () => {
      await refresh()
      pushNotice({ level: 'success', message: 'Marked as not a face.' })
      props.onClose()
    },
    onError: (e) => setError(String(e instanceof Error ? e.message : e)),
  })

  const busy = tag.isPending || clear.isPending || notAFace.isPending

  return (
    <div
      className="face-tagger"
      // The click that opened this must not also count as a click outside it.
      onClick={(e) => e.stopPropagation()}
    >
      <div className="face-tagger-head">
        <span className="person-face"><FaceCrop mediaId={props.mediaId} bbox={props.face.bbox} frameTime={props.face.frameTime} /></span>
        <span><strong>{props.currentName ? `Is this ${props.currentName}?` : 'Who is this?'}</strong><small>{props.currentName ? 'Type the right name, or pick someone.' : props.more > 0 ? `Type a name or pick someone. ${props.more} more in this photo after this.` : 'Type a name or pick someone already named.'}</small></span>
      </div>
      <NamePicker inputRef={inputRef} label="Name of this person" value={name} onChange={setName} disabled={tag.isPending} people={people.data ?? []} onCommit={(chosen) => tag.mutate(chosen)} />

      {error && <div style={{ color: 'var(--danger)', fontSize: 12 }}>{error}</div>}

      <div className="face-tagger-actions">
        <button
          className="small primary"
          disabled={busy || !name.trim()}
          title="Name this person and gather every known appearance into their group"
          onClick={() => tag.mutate(name)}
        >
          {tag.isPending ? 'Gathering…' : 'Save name'}
        </button>
        {props.face.personId != null && (
          <button className="small" disabled={busy} title="Take the name off this face" onClick={() => clear.mutate()}>
            Wrong person
          </button>
        )}
        <button className="small quiet" disabled={busy} title="A poster, a screen or a blur" onClick={() => notAFace.mutate()}>
          Not a face
        </button>
        {props.focus && (
          <button className="small" disabled={busy} onClick={props.onClose}>
            Cancel
          </button>
        )}
      </div>
    </div>
  )
}
