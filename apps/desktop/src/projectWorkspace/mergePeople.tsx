import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import type { PersonSummary } from '@skwad/shared-types'
import * as api from '../api'
import { PersonFace } from '../components/PersonFace'
import { useUi } from '../store'
import { WorkspaceDialog } from './WorkspaceDialog'

/** Two profiles that turn out to be one person: compare the faces, choose the name to keep. */
export function MergePeople({ people, onClose, onMerged }: { people: [PersonSummary, PersonSummary]; onClose: () => void; onMerged: (kept: PersonSummary) => void }) {
  const queryClient = useQueryClient()
  const pushNotice = useUi(s => s.pushNotice)
  const [keep, setKeep] = useState(people[1].id)
  const kept = people.find(person => person.id === keep)!
  const gone = people.find(person => person.id !== keep)!
  const team = kept.team?.trim(), otherTeam = gone.team?.trim()
  const teamsDiffer = Boolean(team && otherTeam && team.toLowerCase() !== otherTeam.toLowerCase())
  const merge = useMutation({
    mutationFn: () => api.mergePeople(kept, gone),
    onSuccess: async () => {
      await Promise.all([['people'], ['person-face'], ['person-thumbs'], ['faces'], ['clusters'], ['media']].map(queryKey => queryClient.invalidateQueries({ queryKey })))
      pushNotice({ level: 'success', message: `${gone.name} is now part of ${kept.name}.`, to: `#/people/${kept.id}` })
      onMerged(kept)
    },
  })
  return <WorkspaceDialog title="Are these the same person?" onClose={() => { if (!merge.isPending) onClose() }}>
    <div className="merge-pair" role="radiogroup" aria-label="Name to keep">
      {people.map(person => <button type="button" role="radio" aria-checked={person.id === keep} key={person.id} disabled={merge.isPending} onClick={() => setKeep(person.id)}>
        <PersonFace personId={person.id} name={person.name} padding={0.5} />
        <strong>{person.name}</strong><small>{person.team && `${person.team} · `}{person.mediaCount} file{person.mediaCount === 1 ? '' : 's'}</small>
        <span className="merge-keep">{person.id === keep ? 'Keep this name' : 'Use this name instead'}</span>
      </button>)}
    </div>
    <p>Every photo of {gone.name} joins {kept.name}, with any notes, and the name {gone.name} goes away. {teamsDiffer && <>The team stays {team}; {otherTeam} is added to the notes. </>}This cannot be undone.</p>
    {merge.isError && <p role="alert" className="pw-error">{String(merge.error)}</p>}
    <div className="pw-dialog-actions"><button type="button" disabled={merge.isPending} onClick={onClose}>Cancel</button><button type="button" className="primary" disabled={merge.isPending} onClick={() => merge.mutate()}>{merge.isPending ? 'Merging…' : `Merge into ${kept.name}`}</button></div>
  </WorkspaceDialog>
}
