/**
 * Full-screen viewer: photos with face bounding boxes drawn over them (§5's
 * bounding-box preview), videos with per-player timestamp chips that seek the
 * player on click (§9).
 *
 * The boxes are the answer to "which of these people do you mean?" — click one
 * and name that face, rather than naming the file and hoping. A photo with
 * several people says so, and says how many.
 */

import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { CSSProperties, MouseEvent as ReactMouseEvent, PointerEvent as ReactPointerEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import type { BoundingBox } from '@skwad/shared-types'
import * as api from '../api'
import { FaceTagger } from './FaceTagger'
import { MediaContextMenu } from './MediaContextMenu'
import { Filmstrip } from './Filmstrip'
import { Icon } from './Icon'
import { MenuButton } from './MenuButton'
import { ViewerSide } from './ViewerSide'
import { formatConfidence, formatCount, formatTime, fullUrl, thumbUrl, videoFrameUrl, videoUrl } from '../media'
import { returnViewerFocus, takeViewerOrigin, useUi } from '../store'
import { useZoom } from './useZoom'
import { go } from '../route'
import { usePreference } from '../routeHooks'
import { needsCheck } from '../secondOpinion'

export function MediaViewer(props: { mediaId: number; preferVideoFaces?: boolean }) {
  const closeViewer = useUi((s) => s.closeViewer)
  const openViewer = useUi((s) => s.openViewer)
  const ids = useUi((s) => s.viewerIds)
  const index = ids.indexOf(props.mediaId)
  const previousId = index > 0 ? ids[index - 1] : undefined
  const nextId = index >= 0 ? ids[index + 1] : undefined
  const show = (id: number | undefined) => { if (id !== undefined) openViewer(id, props.preferVideoFaces, ids) }
  const rootRef = useRef<HTMLDivElement>(null)
  // Keys belong to the viewer while it is open; the thumbnail it came from has them back after.
  useEffect(() => {
    rootRef.current?.focus()
    return returnViewerFocus
  }, [])
  const pushNotice = useUi((s) => s.pushNotice)
  const queryClient = useQueryClient()
  const [showBoxes, setShowBoxes] = useState(true)
  /** The face being named, if any. */
  const [taggingId, setTaggingId] = useState<number | null>(null)
  const [drawingFace, setDrawingFace] = useState(false)
  const [draftBox, setDraftBox] = useState<BoundingBox | null>(null)
  const [videoReviewTime, setVideoReviewTime] = useState<number | null>(null)
  const [videoFaceMode, setVideoFaceMode] = useState(Boolean(props.preferVideoFaces))
  const [reviewFrameState, setReviewFrameState] = useState<'idle' | 'loading' | 'ready' | 'error'>('idle')
  const [reviewFrameRequest, setReviewFrameRequest] = useState(0)
  const [menuAt, setMenuAt] = useState<{ x: number; y: number } | null>(null)
  const drawStart = useRef<{ point: { x: number; y: number }; clientX: number; clientY: number } | null>(null)
  const frameRef = useRef<HTMLDivElement>(null)
  const videoRef = useRef<HTMLVideoElement>(null)
  const stageRef = useRef<HTMLDivElement>(null)
  const [photo, setPhoto] = useState<'loading' | 'ready' | 'failed'>('loading')
  const [attempt, setAttempt] = useState(0)
  const [side, setSide] = usePreference<'open' | 'closed'>('viewer.side', window.innerWidth >= 1000 ? 'open' : 'closed')
  /** The face pointed at, on the picture or in the list beside it. */
  const [hot, setHot] = useState<number | null>(null)

  const media = useQuery({
    queryKey: ['media-item', props.mediaId],
    queryFn: () => api.getMedia(props.mediaId),
  })
  const faces = useQuery({
    queryKey: ['media-faces', props.mediaId],
    queryFn: () => api.mediaFaces(props.mediaId),
  })
  const timelines = useQuery({
    queryKey: ['video-timelines', props.mediaId],
    queryFn: () => api.videoTimelines(props.mediaId),
    enabled: media.data?.mediaType === 'video',
  })
  const sampleFrames = useQuery({
    queryKey: ['video-sample-frames', props.mediaId],
    queryFn: () => api.videoSampleFrames(props.mediaId),
    enabled: media.data?.mediaType === 'video',
  })
  const people = useQuery({ queryKey: ['people'], queryFn: () => api.listPeople(null) })
  const item = media.data
  const picture = item !== undefined && (item?.mediaType === 'photo' ? photo === 'ready' : reviewFrameState === 'ready')
  const { scale, zoom, fit, handlers: zoomHandlers, transform } = useZoom(stageRef, frameRef, Boolean(picture) && !drawingFace)

  useEffect(() => {
    if (!props.preferVideoFaces || !videoFaceMode || media.data?.mediaType !== 'video' || videoReviewTime != null) return
    const firstFaceFrame = faces.data?.find(face => face.assignment !== 'ignored' && face.frameTime != null)?.frameTime
    const firstSample = sampleFrames.data?.[0]
    if (firstFaceFrame != null || firstSample != null) setVideoReviewTime(firstFaceFrame ?? firstSample ?? null)
  }, [faces.data, media.data?.mediaType, props.preferVideoFaces, sampleFrames.data, videoFaceMode, videoReviewTime])

  useEffect(() => {
    setReviewFrameState(videoFaceMode && videoReviewTime != null ? 'loading' : 'idle')
  }, [props.mediaId, videoFaceMode, videoReviewTime, reviewFrameRequest])

  const addFace = useMutation({
    mutationFn: (bbox: BoundingBox) =>
      api.addManualFace(
        props.mediaId,
        bbox,
        media.data?.mediaType === 'video' ? videoReviewTime : null,
      ),
    onSuccess: async (result) => {
      await Promise.all([
        faces.refetch(),
        queryClient.invalidateQueries({ queryKey: ['media-item', props.mediaId] }),
        queryClient.invalidateQueries({ queryKey: ['media'] }),
        queryClient.invalidateQueries({ queryKey: ['faces'] }),
      ])
      setDraftBox(null)
      setDrawingFace(false)
      setTaggingId(result.face.id)
      pushNotice({
        level: 'success',
        message: result.suggestedPerson
          ? `Face found. Best match: ${result.suggestedPerson.name}. Please confirm or correct it.`
          : 'Face added. No safe named match was found, so choose or type the correct name.',
      })
    },
    onError: (error) => {
      setDraftBox(null)
      pushNotice({ level: 'error', message: String(error instanceof Error ? error.message : error) })
    },
  })

  const setEditorial = useMutation({
    mutationFn: api.setMediaEditorial,
    onSuccess: async () => {
      await Promise.all([
        media.refetch(),
        queryClient.invalidateQueries({ queryKey: ['media'] }),
      ])
    },
    onError: (error) =>
      pushNotice({ level: 'error', message: String(error instanceof Error ? error.message : error) }),
  })

  const detectedFrameTimes = (faces.data ?? [])
    .filter((face) => face.frameTime != null)
    .map((face) => face.frameTime!)
  const videoFrameTimes = Array.from(
    new Set(
      [...(sampleFrames.data ?? []), ...detectedFrameTimes].map((timestamp) =>
        Number(timestamp.toFixed(3)),
      ),
    ),
  ).sort((a, b) => a - b)
  const showFrame = (timestamp: number) => {
    setVideoReviewTime(timestamp)
    setDrawingFace(false)
    setDraftBox(null)
    setTaggingId(null)
  }
  const frameChip = useRef<HTMLButtonElement>(null)
  useEffect(() => { frameChip.current?.scrollIntoView({ block: 'nearest', inline: 'nearest' }) }, [videoReviewTime])

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null
      const typing =
        target instanceof HTMLInputElement ||
        target instanceof HTMLTextAreaElement ||
        target instanceof HTMLSelectElement ||
        target?.isContentEditable
      // Escape backs out of tagging first; a second press closes the viewer, so
      // the key never does two things at once.
      // Alt+Left and Alt+Right are Back and Forward.
      if (e.altKey || e.ctrlKey || e.metaKey) return
      // Something is open on top of the preview, and has the keys.
      if (document.querySelector('dialog[open]')) return
      if (e.key === 'Escape') {
        if (typing && taggingId === null) {
          rootRef.current?.focus()
          return
        }
        if (drawingFace) {
          if (addFace.isPending) return
          setDrawingFace(false)
          setDraftBox(null)
          drawStart.current = null
          return
        }
        if (taggingId !== null) {
          setTaggingId(null)
          rootRef.current?.focus()
        } else closeViewer()
      }
      // Every arrow goes to another image. Left and right change file; up and down go through the
      // frames of a video first. A name box keeps them, but gives up left and right while it is empty.
      const step = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[e.key]
      const across = e.key === 'ArrowLeft' || e.key === 'ArrowRight'
      const emptyName = across && target instanceof HTMLInputElement && target.value === '' && target.closest('.face-tagger') !== null
      if (step && (emptyName || (!typing && taggingId === null)) && !drawingFace && !(target instanceof HTMLVideoElement)) {
        e.preventDefault()
        const at = across || !videoFaceMode ? -1 : videoFrameTimes.findIndex((time) => Math.abs(time - (videoReviewTime ?? -1)) < 0.01)
        const frame = at < 0 ? undefined : videoFrameTimes[at + step]
        if (frame !== undefined) showFrame(frame)
        else show(step < 0 ? previousId : nextId)
        return
      }
      if (!typing && picture && !drawingFace && ['+', '=', '-', 'z'].includes(e.key)) {
        e.preventDefault()
        if (e.key === 'z') fit()
        else zoom(e.key === '-' ? 1 / 1.4 : 1.4)
        return
      }
      // Not while typing a name into the tagger.
      if (e.key === 'b' && !typing) setShowBoxes((v) => !v)
      if (e.key === 'i' && !typing) setSide(side === 'open' ? 'closed' : 'open')
      if (e.key === 'n' && !typing && !drawingFace && taggingId === null) {
        const next = (faces.data ?? []).find((face) => face.assignment !== 'ignored' && face.personId == null && (face.frameTime == null || face.frameTime === videoReviewTime))
        if (next) {
          e.preventDefault()
          setShowBoxes(true)
          setTaggingId(next.id)
        }
        return
      }
      if (!item || typing || taggingId !== null || setEditorial.isPending) return
      if (/^[0-5]$/.test(e.key)) {
        e.preventDefault()
        setEditorial.mutate({ media: [item], rating: Number(e.key) })
        return
      }
      const key = e.key.toLowerCase()
      if (key === 'p') {
        e.preventDefault()
        setEditorial.mutate({
          media: [item],
          pickState: item.pickState === 'pick' ? 'none' : 'pick',
        })
      } else if (key === 'x') {
        e.preventDefault()
        setEditorial.mutate({
          media: [item],
          pickState: item.pickState === 'reject' ? 'none' : 'reject',
        })
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [addFace.isPending, closeViewer, drawingFace, item, setEditorial, taggingId, previousId, nextId, picture, side, faces.data, sampleFrames.data, videoFaceMode, videoReviewTime])

  // The picture grows out of the thumbnail it was opened from. Nothing waits for it.
  const drawn = Boolean(item)
  useLayoutEffect(() => {
    const frame = frameRef.current
    if (!drawn || !frame) return
    const origin = takeViewerOrigin()
    const place = frame.getBoundingClientRect()
    if (!origin || place.width < 50 || place.height < 50 || window.matchMedia('(prefers-reduced-motion: reduce)').matches) return
    const x = origin.left + origin.width / 2 - (place.left + place.width / 2)
    const y = origin.top + origin.height / 2 - (place.top + place.height / 2)
    frame.animate([{ transform: `translate(${x}px, ${y}px) scale(${Math.max(origin.width / place.width, origin.height / place.height)})`, opacity: 0.4 }, { transform: 'none', opacity: 1 }], { duration: 220, easing: 'cubic-bezier(0.2, 0, 0, 1)' })
  }, [drawn])

  const steps = ids.length > 1 && index >= 0 && <>
    <button type="button" className="viewer-nav previous" aria-label="Previous (left arrow)" title="Previous (←)" disabled={previousId === undefined} onClick={() => show(previousId)}>‹</button>
    <button type="button" className="viewer-nav next" aria-label="Next (right arrow)" title="Next (→)" disabled={nextId === undefined} onClick={() => show(nextId)}>›</button>
  </>
  if (!item) return (
    <div className="viewer-backdrop dark" ref={rootRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label="Preview">
      <div className="viewer-top"><span className="hint">Preview</span><button className="small" onClick={closeViewer}>Close (Esc)</button></div>
      <div className="viewer-stage">
        {steps}
        {media.isPending ? <p className="hint" role="status">Opening…</p> : <div className="viewer-problem" role="alert">
          <strong>{media.isError ? 'This file could not be opened' : 'This file is no longer in the library'}</strong>
          <span>{media.isError ? media.error.message : 'It may have been removed, or its folder cleared.'}</span>
          {media.isError && <button className="small" onClick={() => void media.refetch()}>Try again</button>}
        </div>}
      </div>
    </div>
  )

  // Rotated photos are stored on their side.
  const [shownWidth, shownHeight] = item.orientation >= 5 ? [item.height, item.width] : [item.width, item.height]

  const personName = (personId: number | null) =>
    people.data?.find((p) => p.id === personId)?.name ?? null

  const visibleFaces = (faces.data ?? []).filter((f) => f.assignment !== 'ignored')
  const taggingFace = visibleFaces.find((face) => face.id === taggingId) ?? null
  const videoFrameFaces = visibleFaces.filter(
    (face) =>
      videoReviewTime != null &&
      face.frameTime != null &&
      Math.abs(face.frameTime - videoReviewTime) < 0.01,
  )
  const reviewingVideoFrame = item.mediaType === 'video' && videoFaceMode
  const shownFaces = reviewingVideoFrame ? videoFrameFaces : visibleFaces
  // With the panel open, the first person without a name is asked about straight away.
  const unnamedFaces = shownFaces.filter((face) => face.personId == null)
  const asking = taggingFace ?? (side === 'open' && !drawingFace ? unnamedFaces[0] ?? null : null)

  const openVideoReview = () => {
    videoRef.current?.pause()
    const unnamedFrame = visibleFaces.find(
      (face) => face.frameTime != null && face.personId == null,
    )?.frameTime
    setVideoReviewTime(unnamedFrame ?? videoFrameTimes[0] ?? null)
    setVideoFaceMode(true)
    setShowBoxes(true)
    setDrawingFace(false)
    setDraftBox(null)
    setTaggingId(null)
  }

  const pointInFrame = (event: ReactPointerEvent<HTMLDivElement>) => {
    const rect = frameRef.current?.getBoundingClientRect()
    if (!rect || rect.width <= 0 || rect.height <= 0) return null
    return {
      x: Math.min(1, Math.max(0, (event.clientX - rect.left) / rect.width)),
      y: Math.min(1, Math.max(0, (event.clientY - rect.top) / rect.height)),
    }
  }

  const boxBetween = (start: { x: number; y: number }, end: { x: number; y: number }): BoundingBox => ({
    x: Math.min(start.x, end.x),
    y: Math.min(start.y, end.y),
    w: Math.abs(end.x - start.x),
    h: Math.abs(end.y - start.y),
  })

  const beginFaceBox = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (!drawingFace || addFace.isPending) return
    const point = pointInFrame(event)
    if (!point) return
    event.preventDefault()
    event.stopPropagation()
    event.currentTarget.setPointerCapture(event.pointerId)
    drawStart.current = { point, clientX: event.clientX, clientY: event.clientY }
    setDraftBox({ x: point.x, y: point.y, w: 0, h: 0 })
  }

  const moveFaceBox = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (!drawingFace || !drawStart.current || addFace.isPending) return
    const point = pointInFrame(event)
    if (!point) return
    event.preventDefault()
    setDraftBox(boxBetween(drawStart.current.point, point))
  }

  const finishFaceBox = (event: ReactPointerEvent<HTMLDivElement>) => {
    const start = drawStart.current
    if (!drawingFace || !start || addFace.isPending) return
    const point = pointInFrame(event)
    drawStart.current = null
    if (!point) {
      setDraftBox(null)
      return
    }
    event.preventDefault()
    event.stopPropagation()

    const frame = frameRef.current?.getBoundingClientRect()
    const wasClick = Math.hypot(event.clientX - start.clientX, event.clientY - start.clientY) < 8
    const box = wasClick && frame
      ? (() => {
          // A click marks the centre; use a roughly 112px square as a useful
          // starting crop. Dragging remains the precise option for large or
          // unusually framed faces.
          const w = Math.min(0.28, Math.max(0.06, 112 / frame.width))
          const h = Math.min(0.28, Math.max(0.06, 112 / frame.height))
          return {
            x: Math.min(1 - w, Math.max(0, point.x - w / 2)),
            y: Math.min(1 - h, Math.max(0, point.y - h / 2)),
            w,
            h,
          }
        })()
      : boxBetween(start.point, point)

    setDraftBox(box)
    addFace.mutate(box)
  }

  const seekTo = (seconds: number) => {
    const video = videoRef.current
    if (video) {
      video.currentTime = seconds
      video.play().catch(() => {})
    }
  }

  return (
    <div className="viewer-backdrop dark" ref={rootRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={`Preview of ${item.filename}`}>
      <div className="viewer-top">
        <div className="viewer-title">
          {index >= 0 && ids.length > 1 && <span className="hint viewer-count">{index + 1} of {ids.length} shown</span>}
          <strong>{item.filename}</strong>
          {item.rating > 0 && <span className="viewer-stars" aria-label={`${item.rating} stars`}>{'★'.repeat(item.rating)}</span>}
          {item.pickState !== 'none' && <span className={`viewer-flag ${item.pickState}`}>{item.pickState}</span>}
        </div>
        <div className="viewer-tools">
          {picture && (
            <div className="viewer-zoom" role="group" aria-label="Zoom">
              <button className="icon-button" aria-label="Zoom out" title="Zoom out (-)" disabled={scale <= 1} onClick={() => zoom(1 / 1.4)}><Icon name="minus" /></button>
              <button className="small" title="Fit the whole picture (Z)" disabled={scale === 1} onClick={fit}>{Math.round(scale * 100)}%</button>
              <button className="icon-button" aria-label="Zoom in" title="Zoom in (+)" disabled={scale >= 8} onClick={() => zoom(1.4)}><Icon name="add" /></button>
            </div>
          )}
          {item.mediaType === 'photo' && (
            <>
              <button
                className={`small${drawingFace ? ' primary' : ''}`}
                disabled={addFace.isPending}
                onClick={() => {
                  setDrawingFace((current) => !current)
                  setDraftBox(null)
                  setTaggingId(null)
                  setShowBoxes(true)
                }}
              >
                {drawingFace ? 'Cancel marking (Esc)' : 'Add missed face'}
              </button>
              <button className="small" onClick={() => setShowBoxes((v) => !v)}>
                {showBoxes ? 'Hide faces (b)' : 'Show faces (b)'}
              </button>
            </>
          )}
          {item.mediaType === 'video' && (
            <>
              <button
                className={`small${reviewingVideoFrame ? ' primary' : ''}`}
                onClick={() => {
                  if (reviewingVideoFrame) {
                    setVideoFaceMode(false)
                    setVideoReviewTime(null)
                    setDrawingFace(false)
                    setDraftBox(null)
                    setTaggingId(null)
                  } else {
                    openVideoReview()
                  }
                }}
              >
                {reviewingVideoFrame ? 'Play original video' : 'Show tagged faces'}
              </button>
              {reviewingVideoFrame && videoReviewTime != null && (
                <>
                  <button
                    className={`small${drawingFace ? ' primary' : ''}`}
                    disabled={addFace.isPending}
                    onClick={() => {
                      setDrawingFace((current) => !current)
                      setDraftBox(null)
                      setTaggingId(null)
                      setShowBoxes(true)
                    }}
                  >
                    {drawingFace ? 'Cancel marking (Esc)' : 'Add missed face'}
                  </button>
                  <button className="small" onClick={() => setShowBoxes((value) => !value)}>
                    {showBoxes ? 'Hide faces (b)' : 'Show faces (b)'}
                  </button>
                </>
              )}
            </>
          )}
          {document.fullscreenEnabled && (
            <button className="icon-button" aria-label="Full screen" title="Full screen" onClick={() => void (document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen())}><Icon name="expand" /></button>
          )}
          <button className="icon-button" aria-label="About this file" title="People, rating, tags and details (I)" aria-pressed={side === 'open'} onClick={() => setSide(side === 'open' ? 'closed' : 'open')}><Icon name="panel" /></button>
          <MenuButton label="More actions" items={[
            { label: 'All files in this folder', run: () => go({ name: 'folder', shootId: item.shootId }) },
            { label: 'Show on disk', run: () => void api.revealMedia(item) },
          ]} />
          <button className="small" onClick={closeViewer}>
            Close (Esc)
          </button>
        </div>
      </div>

      <div className="viewer-body">
      <div className="viewer-main">
      {item.mediaType === 'photo' && drawingFace && (
        <div className="viewer-prompt manual-face-prompt">
          {addFace.isPending
            ? 'Reading the marked face and comparing it with named faces…'
            : 'Click the centre of a missed face, or drag a tight box around it.'}
        </div>
      )}

      <div
        ref={stageRef}
        className={`viewer-stage${scale > 1 ? ' zoomed' : ''}`}
        {...zoomHandlers}
        onClick={(e) => e.target === e.currentTarget && closeViewer()}
        onDoubleClick={(e) => { if (picture && !drawingFace && !(e.target as HTMLElement).closest('button, .face-box')) { if (scale > 1) fit(); else zoom(2.5, { x: e.clientX, y: e.clientY }) } }}
      >
        {steps}
        <div
          ref={frameRef}
          className={`frame${drawingFace ? ' drawing-face' : ''}${hot !== null ? ' has-hot' : ''}`}
          style={{ transform, '--zoom': scale } as CSSProperties}
          onPointerDown={beginFaceBox}
          onPointerMove={moveFaceBox}
          onPointerUp={finishFaceBox}
          onPointerCancel={() => {
            drawStart.current = null
            if (!addFace.isPending) setDraftBox(null)
          }}
          onContextMenu={(e: ReactMouseEvent<HTMLDivElement>) => {
            if (drawingFace) return
            e.preventDefault()
            setMenuAt({ x: e.clientX, y: e.clientY })
          }}
        >
          {item.mediaType === 'photo' ? (
            <>
              {/* The thumbnail holds the picture's place until the full one arrives. */}
              {photo === 'loading' && item.thumbnailPath && (
                <img className="viewer-placeholder" src={thumbUrl(item.id)} alt="" style={shownWidth && shownHeight ? { aspectRatio: `${shownWidth} / ${shownHeight}`, width: `min(100cqw, 100cqh * ${shownWidth / shownHeight})` } : undefined} />
              )}
              {photo === 'loading' && <p className="hint viewer-loading" role="status">Loading full size…</p>}
              {photo === 'failed' ? (
                <div className="viewer-problem" role="alert">
                  <strong>This photo could not be loaded</strong>
                  <span>The folder may be offline, or the file moved. You can still look at the others.</span>
                  <button className="small" onClick={() => { setPhoto('loading'); setAttempt((n) => n + 1) }}>Try again</button>
                </div>
              ) : (
                <img key={attempt} className={photo === 'ready' ? undefined : 'viewer-pending'} src={fullUrl(item.id)} alt={item.filename} draggable={false} onLoad={() => setPhoto('ready')} onError={() => setPhoto('failed')} />
              )}
              {showBoxes && photo === 'ready' &&
                visibleFaces.map((face) => (
                  <div
                    key={face.id}
                    onPointerEnter={() => setHot(face.id)}
                    onPointerLeave={() => setHot(null)}
                    className={`face-box taggable${asking?.id === face.id ? ' tagging' : ''}${hot === face.id ? ' hot' : ''}${face.bbox.y < 0.05 ? ' low' : ''}${
                      face.personId == null ? ' unnamed' : needsCheck(face) ? ' check' : ''
                    }`}
                    style={{
                      left: `${face.bbox.x * 100}%`,
                      top: `${face.bbox.y * 100}%`,
                      width: `${face.bbox.w * 100}%`,
                      height: `${face.bbox.h * 100}%`,
                    }}
                    title={needsCheck(face) ? 'The second opinion doubts this name. Click to change who this is' : personName(face.personId) ? 'Click to change who this is' : 'Click to name this person'}
                    onClick={(e) => {
                      e.stopPropagation()
                      setDrawingFace(false)
                      setDraftBox(null)
                      setTaggingId((current) => (current === face.id ? null : face.id))
                    }}
                  >
                    <span>
                      {personName(face.personId) ?? (asking?.id === face.id ? 'Who is this?' : '+ Name')}{needsCheck(face) && ' · check'}
                    </span>
                  </div>
                ))}
              {draftBox && (
                <div
                  className="manual-face-box"
                  style={{
                    left: `${draftBox.x * 100}%`,
                    top: `${draftBox.y * 100}%`,
                    width: `${draftBox.w * 100}%`,
                    height: `${draftBox.h * 100}%`,
                  }}
                />
              )}
            </>
          ) : reviewingVideoFrame && videoReviewTime != null ? (
            <>
              <img
                key={`${videoReviewTime}-${reviewFrameRequest}`}
                className={reviewFrameState === 'ready' ? 'review-frame ready' : 'review-frame'}
                src={`${videoFrameUrl(item.id, videoReviewTime)}&request=${reviewFrameRequest}`}
                alt={`${item.filename} at ${formatTime(videoReviewTime)}`}
                onLoad={() => {
                  setReviewFrameState('ready')
                  const currentIndex = videoFrameTimes.findIndex(
                    (timestamp) => Math.abs(timestamp - videoReviewTime) < 0.01,
                  )
                  const nextTimestamp = videoFrameTimes[currentIndex + 1]
                  if (nextTimestamp != null) {
                    const nextFrame = new Image()
                    nextFrame.src = videoFrameUrl(item.id, nextTimestamp)
                  }
                }}
                onError={() => setReviewFrameState('error')}
              />
              {reviewFrameState === 'loading' && (
                <div className="review-frame-status" role="status" aria-live="polite">
                  <span className="review-frame-spinner" aria-hidden="true" />
                  <strong>Opening tagged frame…</strong>
                  <span>Preparing a lightweight preview. The original 4K video stays closed.</span>
                </div>
              )}
              {reviewFrameState === 'error' && (
                <div className="review-frame-status" role="alert">
                  <strong>Couldn’t open this frame</strong>
                  <span>Try loading the analysed sample again.</span>
                  <button
                    className="small"
                    onClick={() => setReviewFrameRequest((request) => request + 1)}
                  >
                    Try again
                  </button>
                </div>
              )}
              {reviewFrameState === 'ready' && showBoxes &&
                videoFrameFaces.map((face) => (
                  <div
                    key={face.id}
                    onPointerEnter={() => setHot(face.id)}
                    onPointerLeave={() => setHot(null)}
                    className={`face-box taggable${asking?.id === face.id ? ' tagging' : ''}${hot === face.id ? ' hot' : ''}${face.bbox.y < 0.05 ? ' low' : ''}${
                      face.personId == null ? ' unnamed' : needsCheck(face) ? ' check' : ''
                    }`}
                    style={{
                      left: `${face.bbox.x * 100}%`,
                      top: `${face.bbox.y * 100}%`,
                      width: `${face.bbox.w * 100}%`,
                      height: `${face.bbox.h * 100}%`,
                    }}
                    title={needsCheck(face) ? 'The second opinion doubts this name. Click to change who this is' : personName(face.personId) ? 'Click to change who this is' : 'Click to name this person'}
                    onClick={(event) => {
                      event.stopPropagation()
                      setDrawingFace(false)
                      setDraftBox(null)
                      setTaggingId((current) => (current === face.id ? null : face.id))
                    }}
                  >
                    <span>
                      {personName(face.personId) ?? (asking?.id === face.id ? 'Who is this?' : '+ Name')}{needsCheck(face) && ' · check'}
                    </span>
                  </div>
                ))}
              {draftBox && (
                <div
                  className="manual-face-box"
                  style={{
                    left: `${draftBox.x * 100}%`,
                    top: `${draftBox.y * 100}%`,
                    width: `${draftBox.w * 100}%`,
                    height: `${draftBox.h * 100}%`,
                  }}
                />
              )}
            </>
          ) : reviewingVideoFrame ? (
            <div className="video-face-empty" role="status">
              <strong>{faces.isError || sampleFrames.isError ? 'Couldn’t load tagged faces' : faces.isPending || sampleFrames.isPending ? 'Loading tagged faces…' : 'No tagged faces found'}</strong>
              <span>{faces.isError || sampleFrames.isError ? 'The analysed sample data could not be opened.' : faces.isPending || sampleFrames.isPending ? 'Opening analysed sample frames without loading the 4K video.' : 'SKWAD did not find a face in the analysed sample frames for this video.'}</span>
              {(faces.isError || sampleFrames.isError) && <button onClick={() => { void faces.refetch(); void sampleFrames.refetch() }}>Try again</button>}
            </div>
          ) : (
            <video
              ref={videoRef}
              src={videoUrl(item.id)}
              controls
              autoPlay
            />
          )}
        </div>
      </div>

      {menuAt && (
        <MediaContextMenu
          media={item}
          x={menuAt.x}
          y={menuAt.y}
          onClose={() => setMenuAt(null)}
          onShowFolder={() => void api.revealMedia(item)}
          onEditorial={(args) => setEditorial.mutate({ media: [item], ...args })}
        />
      )}


      {reviewingVideoFrame && videoReviewTime != null && videoFrameTimes.length > 0 && (
        <div className="video-sample-nav" aria-label="Analysed video samples">
          <span className="hint">Sample frames <kbd>↑</kbd> <kbd>↓</kbd></span>
          {videoFrameTimes.map((timestamp, index) => {
            const frameFaces = visibleFaces.filter(
              (face) => face.frameTime != null && Math.abs(face.frameTime - timestamp) < 0.01,
            )
            const unnamed = frameFaces.filter((face) => face.personId == null).length
            const named = frameFaces.length - unnamed
            return (
              <button
                key={timestamp}
                ref={Math.abs(timestamp - videoReviewTime) < 0.01 ? frameChip : undefined}
                className={`chip${named > 0 ? ' known' : ''}${Math.abs(timestamp - videoReviewTime) < 0.01 ? ' active' : ''}`}
                onClick={() => showFrame(timestamp)}
                title={named > 0 ? `Here: ${[...new Set(frameFaces.map((face) => personName(face.personId)).filter(Boolean))].join(', ')}` : undefined}
              >
                {index + 1}. {formatTime(timestamp)}{named > 0 && <span className="who"> · {named} named</span>}{unnamed > 0 ? ` · ${unnamed} to name` : ''}
              </button>
            )
          })}
        </div>
      )}

      {reviewingVideoFrame && videoReviewTime != null && !drawingFace && (
        <div className="viewer-prompt">
          Analysed sample at {formatTime(videoReviewTime)} · {formatCount(videoFrameFaces.length)} face
          {videoFrameFaces.length === 1 ? '' : 's'} — click a face to name and group the complete video.
        </div>
      )}

      {reviewingVideoFrame && videoReviewTime != null && drawingFace && (
        <div className="viewer-prompt manual-face-prompt">
          {addFace.isPending
            ? 'Reading the marked face and comparing it with named faces…'
            : 'Click the centre of a missed face, or drag a tight box around it.'}
        </div>
      )}

      {item.mediaType === 'video' && timelines.data && timelines.data.length > 0 && (
        <div className="timeline-chips">
          {timelines.data.map((timeline) =>
            timeline.appearances.map((appearance) => (
              <button
                key={appearance.id}
                className={`chip ${timeline.personId === null ? 'unknown' : 'known'}`}
                onClick={() => {
                  if (reviewingVideoFrame) {
                    showFrame(appearance.timestamp)
                  } else {
                    seekTo(appearance.timestamp)
                  }
                }}
                title={`Confidence ${formatConfidence(appearance.confidence)}`}
              >
                <span className="who">{timeline.personName ?? 'Unknown'}</span> · {formatTime(appearance.timestamp)}
                {appearance.endTimestamp != null && formatTime(appearance.endTimestamp) !== formatTime(appearance.timestamp) && `–${formatTime(appearance.endTimestamp)}`}
              </button>
            )),
          )}
        </div>
      )}
      {ids.length > 1 && index >= 0 && <Filmstrip ids={ids} current={props.mediaId} onShow={(id) => show(id)} />}
      </div>
      {(side === 'open' || asking) && (
        <div className={`viewer-right${side === 'open' ? '' : ' over'}`}>
          {asking && (
            <FaceTagger
              key={asking.id}
              face={asking}
              currentName={personName(asking.personId)}
              mediaId={item.id}
              focus={taggingId !== null}
              more={unnamedFaces.filter((face) => face.id !== asking.id).length}
              onClose={() => setTaggingId(null)}
              onNamed={() => setTaggingId(unnamedFaces.find((face) => face.id !== asking.id && face.clusterId !== asking.clusterId)?.id ?? null)}
            />
          )}
          {side === 'open' && (
            <ViewerSide
              item={item}
              faces={item.mediaType === 'video' && !reviewingVideoFrame ? visibleFaces : shownFaces}
              nameOf={personName}
              hot={hot}
              onHot={setHot}
              taggingId={asking?.id ?? null}
              onTag={(id) => { setDrawingFace(false); setDraftBox(null); setShowBoxes(true); setTaggingId(taggingId === id ? null : id) }}
              onEditorial={(change) => setEditorial.mutate({ media: [item], ...change })}
              busy={setEditorial.isPending}
            />
          )}
        </div>
      )}
      </div>
    </div>
  )
}
