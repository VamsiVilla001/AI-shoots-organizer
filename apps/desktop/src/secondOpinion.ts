/**
 * What the second model (Jev) made of a suggested name. It is advice: it marks a match for a
 * look, and never names, confirms or removes anything.
 */

import type { Face } from '@skwad/shared-types'

/** Below this chance that the face and the player are one person, the match is marked. */
const DOUBT_BELOW = 0.5

type Judged = Pick<Face, 'assignment' | 'personId' | 'secondOpinion'>

/** `null` when there is no suggestion to judge, or the model had no doubt. */
export function secondOpinion(face: Judged): 'check' | 'unchecked' | null {
  if (face.assignment !== 'suggested' || face.personId == null) return null
  if (face.secondOpinion == null) return 'unchecked'
  return face.secondOpinion < DOUBT_BELOW ? 'check' : null
}

export const needsCheck = (face: Judged) => secondOpinion(face) === 'check'

/** One line on how far the second opinions got with these faces, or `null` with no suggestions. */
export function opinionSummary(faces: Judged[]): string | null {
  const suggested = faces.filter(face => face.assignment === 'suggested' && face.personId != null)
  if (suggested.length === 0) return null
  const check = suggested.filter(needsCheck).length
  const unchecked = suggested.filter(face => secondOpinion(face) === 'unchecked').length
  const parts = [check > 0 ? `${check} to check` : unchecked < suggested.length ? 'no doubts' : null, unchecked > 0 ? `${unchecked} not checked` : null]
  return `Second opinion: ${parts.filter(Boolean).join(', ')}`
}
