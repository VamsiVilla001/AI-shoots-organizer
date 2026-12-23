import type { Face, Media, MediaPickState } from '@skwad/shared-types'
import { formatBytes, formatConfidence, formatDate } from '../media'
import { go } from '../route'
import { FaceCrop } from './FaceCrop'
import { Icon } from './Icon'
import { StarRating } from './StarRating'
import { TagNamesDatalist, TagPicker } from './TagPicker'

/**
 * What the preview knows about the picture: who is in it, what it is rated, its tags and details.
 * Pointing at a person here lights up their box on the picture, and the other way round.
 */
export function ViewerSide({ item, faces, nameOf, hot, onHot, taggingId, onTag, onEditorial, busy }: {
  item: Media
  faces: Face[]
  nameOf: (personId: number | null) => string | null
  hot: number | null
  onHot: (faceId: number | null) => void
  taggingId: number | null
  onTag: (faceId: number) => void
  onEditorial: (change: { rating?: number; pickState?: MediaPickState }) => void
  busy: boolean
}) {
  // A video has one row per sampled frame; one row per person says as much.
  const seen = new Set<number>()
  // The face being asked about has its own card above this list.
  const rows = faces.filter((face) => face.id !== taggingId && (face.personId === null || (!seen.has(face.personId) && seen.add(face.personId))))
  const details: Array<[string, string | null]> = [
    ['Taken', item.capturedAt ? formatDate(item.capturedAt) : null],
    ['Size', item.width && item.height ? `${item.width} × ${item.height}` : null],
    ['File', formatBytes(item.fileSize)],
    ['Camera', item.cameraModel],
    ['Lens', item.lens],
    ['Exposure', [item.shutter, item.aperture && `f/${item.aperture}`, item.iso && `ISO ${item.iso}`].filter(Boolean).join(' · ') || null],
  ]
  const flag = (state: MediaPickState) => onEditorial({ pickState: item.pickState === state ? 'none' : state })
  return <aside className="viewer-side" aria-label="About this file">
    <section>
      <h2>{taggingId === null ? 'People' : 'Also here'}{rows.length > 0 && <span>{rows.length}</span>}</h2>
      {rows.length === 0 && taggingId !== null && <p className="hint">Nobody else.</p>}
      {rows.length === 0 && taggingId === null && <p className="hint">No faces were found here. Use Add missed face to mark one.</p>}
      <ul className="viewer-people">
        {rows.map((face) => {
          const name = nameOf(face.personId)
          return <li key={face.id} className={`${hot === face.id ? 'hot ' : ''}${taggingId === face.id ? 'tagging ' : ''}${name ? '' : 'unnamed'}`} onPointerEnter={() => onHot(face.id)} onPointerLeave={() => onHot(null)}>
            <button type="button" className="viewer-person-name" title={name ? 'Change who this is' : 'Say who this is'} onFocus={() => onHot(face.id)} onBlur={() => onHot(null)} onClick={() => onTag(face.id)}>
              <span className="person-face"><FaceCrop mediaId={item.id} bbox={face.bbox} frameTime={face.frameTime} /></span>
              <span><strong>{name ?? 'Who is this?'}</strong>{face.recognitionConfidence != null && <small>{formatConfidence(face.recognitionConfidence)} match</small>}</span>
            </button>
            {face.personId !== null && name && <button type="button" className="icon-button" aria-label={`All photos of ${name}`} title={`All photos of ${name}`} onClick={() => go({ name: 'person', personId: face.personId! })}><Icon name="albums" /></button>}
          </li>
        })}
      </ul>
    </section>
    <section>
      <h2>Rating</h2>
      <div className="viewer-rate">
        <StarRating value={item.rating} disabled={busy} onRate={(rating) => onEditorial({ rating })} />
        <button type="button" className="small" aria-pressed={item.pickState === 'pick'} title="Pick (P)" disabled={busy} onClick={() => flag('pick')}>Pick</button>
        <button type="button" className="small" aria-pressed={item.pickState === 'reject'} title="Reject (X)" disabled={busy} onClick={() => flag('reject')}>Reject</button>
      </div>
    </section>
    <section>
      <h2>Tags</h2>
      <TagNamesDatalist />
      <TagPicker kind="media" assetKey={String(item.id)} compact label="" />
    </section>
    <section>
      <h2>Details</h2>
      <dl>{details.map(([label, value]) => value && <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}</dl>
    </section>
  </aside>
}
