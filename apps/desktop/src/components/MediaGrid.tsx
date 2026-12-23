import { useState, type CSSProperties, type MouseEvent } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import type { Media, MediaPickState } from '@skwad/shared-types'
import * as api from '../api'
import { formatTime, thumbUrl } from '../media'
import { useUi } from '../store'
import { MediaContextMenu } from './MediaContextMenu'
import { StarRating } from './StarRating'

/**
 * The thumbnail grid used for browsing and for sorting.
 *
 * A click always opens the preview. Selecting is done with the box in the
 * corner, Ctrl/Cmd-click, or Shift-click for a range, so looking at a file
 * never disturbs what is selected.
 */
export function MediaGrid(props: {
  media: Media[]
  selected?: Set<number>
  /** `additive` is Ctrl/Cmd-click: add or remove rather than replace. */
  onToggleSelect?: (mediaId: number, additive: boolean) => void
  /** Shift-click: select everything between the last click and this tile. */
  onSelectRange?: (mediaId: number) => void
  /** Names of the groups this file already sits in, drawn as chips. */
  groupsFor?: (mediaId: number) => string[]
  /** A drag started on this tile — the screen turns it into a payload. */
  onDragMedia?: (mediaId: number) => void
  /** Extra per-tile label, e.g. the album's match confidence. */
  cornerLabels?: ReadonlyMap<number, string>
  /** Persists stars and pick/reject flags. The focused tile is used unless it
   *  belongs to the current selection, in which case the whole selection is updated. */
  onEditorial?: (args: {
    media: api.Seen[]
    rating?: number
    pickState?: MediaPickState
  }) => void
  editorialBusy?: boolean
  /** Cut/Copy for pasting onto a collection; omitted where that makes no sense. */
  onClipboard?: (mode: 'cut' | 'copy', media: Media[]) => void
  /** Whether the current browsing context has a group to cut files out of. */
  canCut?: boolean
  emptyTitle?: string
  emptyHint?: string
  /** Open videos on analysed sample frames, avoiding a heavy original video stream. */
  preferVideoFaces?: boolean
  /** Thumbnails in a grid (default) or one file per row with its name. */
  layout?: 'tiles' | 'list'
  /** Smallest width of a tile, in pixels. */
  tileSize?: number
}) {
  const openViewer = useUi((s) => s.openViewer)
  const queryClient = useQueryClient()
  const openMedia = (item: Media) => {
    // The preview can draw at once from what the list already knows, and reads the rest behind it.
    if (!queryClient.getQueryData(['media-item', item.id])) queryClient.setQueryData(['media-item', item.id], item, { updatedAt: 0 })
    openViewer(item.id, Boolean(props.preferVideoFaces), props.media.map((m) => m.id))
  }
  const selecting = (props.selected?.size ?? 0) > 0
  const pick = (id: number, range: boolean) => {
    if (range && props.onSelectRange) props.onSelectRange(id)
    else props.onToggleSelect?.(id, true)
  }
  const [menu, setMenu] = useState<{ mediaId: number; x: number; y: number } | null>(null)
  const menuItem = props.media.find((item) => item.id === menu?.mediaId)
  /** Right-clicking inside the selection acts on all of it; outside it, on just that tile. */
  const clipboardTargets = (item: Media) =>
    props.selected?.has(item.id) && props.selected.size > 1
      ? props.media.filter((candidate) => props.selected!.has(candidate.id))
      : [item]
  if (props.media.length === 0) {
    return (
      <div className="empty-state">
        <div className="big">{props.emptyTitle ?? 'No media here yet'}</div>
        <div>{props.emptyHint ?? 'Files will appear as the scanner indexes them.'}</div>
      </div>
    )
  }

  return (
    <>
    <div className={`media-grid${props.layout === 'list' ? ' list' : ''}${selecting ? ' selecting' : ''}`} style={props.tileSize ? { '--tile': `${props.tileSize}px` } as CSSProperties : undefined}>
      {props.media.map((item) => {
        const isSelected = props.selected?.has(item.id) ?? false
        const chips = props.groupsFor?.(item.id) ?? []
        return (
          <div
            key={item.id}
            className={`media-tile${isSelected ? ' selected' : ''}`}
            tabIndex={0}
            role="button"
            draggable={props.onDragMedia !== undefined}
            onDragStart={(e) => {
              props.onDragMedia?.(item.id)
              // The payload itself travels in the screen's state; the data
              // transfer only has to make the drag legal and show a copy cursor.
              e.dataTransfer.setData('text/plain', String(item.id))
              e.dataTransfer.effectAllowed = 'copy'
            }}
            onClick={(e) => {
              if (props.onToggleSelect && (e.shiftKey || e.ctrlKey || e.metaKey)) pick(item.id, e.shiftKey)
              else openMedia(item)
            }}
            onContextMenu={(e: MouseEvent<HTMLDivElement>) => {
              e.preventDefault()
              setMenu({ mediaId: item.id, x: e.clientX, y: e.clientY })
            }}
            onKeyDown={(event) => {
              // Space selects, Enter opens.
              if (event.key === ' ') {
                event.preventDefault()
                props.onToggleSelect?.(item.id, true)
                return
              }
              if (event.key === 'Enter') {
                event.preventDefault()
                openMedia(item)
                return
              }
              if (!props.onEditorial || props.editorialBusy) return
              const mediaIds = isSelected && props.selected?.size ? [...props.selected] : [item.id]
              // A selected file that is filtered out of view has no revision to send.
              const media = mediaIds.map((id) => props.media.find((m) => m.id === id) ?? { id })
              if (/^[0-5]$/.test(event.key)) {
                event.preventDefault()
                props.onEditorial({ media, rating: Number(event.key) })
                return
              }
              const key = event.key.toLowerCase()
              if (key === 'p') {
                event.preventDefault()
                props.onEditorial({
                  media,
                  pickState: item.pickState === 'pick' ? 'none' : 'pick',
                })
              } else if (key === 'x') {
                event.preventDefault()
                props.onEditorial({
                  media,
                  pickState: item.pickState === 'reject' ? 'none' : 'reject',
                })
              }
            }}
            title={`${item.filename}\n${item.path}${
              chips.length > 0 ? `\nIn: ${chips.join(', ')}` : ''
            }\nShortcuts: 1–5 stars · 0 clears · P pick · X reject`}
          >
            {item.thumbnailPath ? (
              <img src={thumbUrl(item.id)} alt={item.filename} loading="lazy" />
            ) : (
              <div className="placeholder">
                {item.processingStatus === 'failed' ? 'Failed' : item.processingStatus === 'analysed' || item.processingStatus === 'skipped' ? 'Preview unavailable' : 'Indexing…'}
              </div>
            )}
            {props.cornerLabels?.get(item.id) && (
              <span className="corner confidence">{props.cornerLabels.get(item.id)}</span>
            )}
            {item.mediaType === 'video' && (
              <span className="corner">{item.duration ? formatTime(item.duration) : 'video'}</span>
            )}
            {item.faceCount > 0 && item.mediaType === 'photo' && (
              <span className="corner">
                {item.faceCount} face{item.faceCount > 1 ? 's' : ''}
              </span>
            )}
            {item.mediaType === 'photo' && item.qualityScore !== null && (
              <div className="quality-badges">
                {item.duplicateCount > 1 && (
                  <span className="quality-badge duplicate">{item.duplicateCount} similar</span>
                )}
                {item.isBestShot && item.duplicateCount > 1 && (
                  <span className="quality-badge best">★ Best</span>
                )}
                <span className="quality-badge">Quality {Math.round(item.qualityScore * 100)}</span>
              </div>
            )}
            {props.onEditorial && (
              <div className={`tile-rate${item.rating > 0 ? ' rated' : ''}`}>
                <StarRating value={item.rating} disabled={props.editorialBusy} onRate={(rating) => props.onEditorial!({ media: [item], rating })} />
              </div>
            )}
            {((item.rating > 0 && !props.onEditorial) || item.pickState !== 'none') && (
              <div className="editorial-badges">
                {item.rating > 0 && !props.onEditorial && <span>{'★'.repeat(item.rating)}</span>}
                {item.pickState === 'pick' && <span className="pick">PICK</span>}
                {item.pickState === 'reject' && <span className="reject">REJECT</span>}
              </div>
            )}
            {chips.length > 0 && (
              <div className="group-chips">
                {chips.slice(0, 2).map((name) => (
                  <span key={name} className="chip" title={name}>
                    {name}
                  </span>
                ))}
                {chips.length > 2 && <span className="chip">+{chips.length - 2}</span>}
              </div>
            )}
            {props.onToggleSelect && (
              <button
                type="button"
                className="tile-check"
                aria-label={`Select ${item.filename}`}
                aria-pressed={isSelected}
                title="Select"
                onClick={(e) => { e.stopPropagation(); pick(item.id, e.shiftKey) }}
                onKeyDown={(e) => e.stopPropagation()}
              >✓</button>
            )}
            <div className="overlay">{item.filename}</div>
          </div>
        )
      })}
    </div>
    {menu && menuItem && (
      <MediaContextMenu
        media={menuItem}
        x={menu.x}
        y={menu.y}
        onClose={() => setMenu(null)}
        onOpen={() => openMedia(menuItem)}
        onShowFolder={() => void api.revealMedia(menuItem)}
        onEditorial={props.onEditorial ? (args) => props.onEditorial!({ media: [menuItem], ...args }) : undefined}
        onClipboard={props.onClipboard ? (mode) => props.onClipboard!(mode, clipboardTargets(menuItem)) : undefined}
        canCut={props.canCut}
        clipboardCount={clipboardTargets(menuItem).length}
        onSendToPremiere={() => {
          const isMenuItemSelected = props.selected?.has(menuItem.id) ?? false
          const mediaIds = isMenuItemSelected && props.selected?.size ? [...props.selected] : [menuItem.id]
          const label = mediaIds.length === 1 ? menuItem.filename : undefined
          void api
            .sendMediaToPremiere(mediaIds, label)
            .then(() => useUi.getState().pushNotice({ level: 'success', message: `Sent ${mediaIds.length} file${mediaIds.length === 1 ? '' : 's'} to Premiere — open the panel there to see it land.` }))
            .catch((error) => useUi.getState().pushNotice({ level: 'error', message: String(error) }))
        }}
      />
    )}
    </>
  )
}
