import { useEffect, useRef, useState, type PointerEvent, type RefObject } from 'react'

const MAX = 8
const FIT = { scale: 1, x: 0, y: 0 }

/**
 * Zoom and pan for the picture in the viewer. The frame is moved with a transform, so the
 * face boxes drawn inside it stay on the faces. Never smaller than fitted, never dragged away.
 */
export function useZoom(stage: RefObject<HTMLElement | null>, frame: RefObject<HTMLElement | null>, enabled: boolean) {
  const [view, setView] = useState(FIT)
  const pointers = useRef(new Map<number, { x: number; y: number }>())
  const dragged = useRef(false)

  const bounded = (next: typeof FIT) => {
    const scale = Math.min(MAX, Math.max(1, next.scale))
    const spareX = Math.max(0, ((frame.current?.offsetWidth ?? 0) * scale - (stage.current?.clientWidth ?? 0)) / 2)
    const spareY = Math.max(0, ((frame.current?.offsetHeight ?? 0) * scale - (stage.current?.clientHeight ?? 0)) / 2)
    return scale === 1 ? FIT : { scale, x: Math.min(spareX, Math.max(-spareX, next.x)), y: Math.min(spareY, Math.max(-spareY, next.y)) }
  }
  /** Zooms about a point on screen, or the middle. */
  const zoom = (factor: number, at?: { x: number; y: number }) => setView((current) => {
    const scale = Math.min(MAX, Math.max(1, current.scale * factor))
    const rect = frame.current?.getBoundingClientRect()
    if (!rect) return current
    const from = at ? { x: at.x - (rect.left + rect.width / 2 - current.x), y: at.y - (rect.top + rect.height / 2 - current.y) } : { x: 0, y: 0 }
    const ratio = scale / current.scale
    return bounded({ scale, x: from.x - (from.x - current.x) * ratio, y: from.y - (from.y - current.y) * ratio })
  })
  const fit = () => setView(FIT)

  useEffect(() => { if (!enabled) setView(FIT) }, [enabled])
  // React's wheel handler cannot stop the page behind from scrolling.
  const latest = useRef(zoom)
  latest.current = zoom
  useEffect(() => {
    const element = stage.current
    if (!element || !enabled) return
    const wheel = (event: WheelEvent) => {
      event.preventDefault()
      latest.current(Math.exp(-event.deltaY * 0.0015), { x: event.clientX, y: event.clientY })
    }
    element.addEventListener('wheel', wheel, { passive: false })
    return () => element.removeEventListener('wheel', wheel)
  }, [enabled, stage])

  const handlers = {
    onPointerDown: (event: PointerEvent<HTMLElement>) => {
      dragged.current = false
      if (enabled && event.button === 0) pointers.current.set(event.pointerId, { x: event.clientX, y: event.clientY })
    },
    onPointerMove: (event: PointerEvent<HTMLElement>) => {
      const before = pointers.current.get(event.pointerId)
      if (!before) return
      const now = { x: event.clientX, y: event.clientY }
      const other = [...pointers.current].find(([id]) => id !== event.pointerId)?.[1]
      if (!other && view.scale === 1) return
      // A few pixels of movement is still a click, which names a face or closes the viewer.
      if (!dragged.current && !other && Math.hypot(now.x - before.x, now.y - before.y) < 5) return
      dragged.current = true
      event.currentTarget.setPointerCapture(event.pointerId)
      pointers.current.set(event.pointerId, now)
      if (other) {
        const was = Math.hypot(before.x - other.x, before.y - other.y)
        if (was > 0) zoom(Math.hypot(now.x - other.x, now.y - other.y) / was, { x: (now.x + other.x) / 2, y: (now.y + other.y) / 2 })
      } else setView((current) => bounded({ ...current, x: current.x + now.x - before.x, y: current.y + now.y - before.y }))
    },
    onPointerUp: (event: PointerEvent<HTMLElement>) => { pointers.current.delete(event.pointerId) },
    onPointerCancel: (event: PointerEvent<HTMLElement>) => { pointers.current.delete(event.pointerId) },
    onClickCapture: (event: { stopPropagation: () => void }) => {
      if (dragged.current) event.stopPropagation()
      dragged.current = false
    },
  }
  const transform = view.scale === 1 ? undefined : `translate(${view.x}px, ${view.y}px) scale(${view.scale})`
  return { scale: view.scale, zoom, fit, handlers, transform }
}
