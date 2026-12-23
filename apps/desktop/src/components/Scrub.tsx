import { useEffect, useState, type ReactNode } from 'react'
import { thumbUrl } from '../media'

const MOST = 12

/**
 * A cover you can look through without opening: sweep the mouse across it and the photos go by.
 * `onNear` is called once, when the pointer first arrives, so covers off to the side cost nothing.
 */
export function Scrub({ ids, children, onNear }: { ids: number[]; children: ReactNode; onNear?: () => void }) {
  const [at, setAt] = useState<number | null>(null)
  const shown = ids.length > MOST ? Array.from({ length: MOST }, (_, i) => ids[Math.floor((i * ids.length) / MOST)]!) : ids
  const near = at !== null
  // Fetched as the pointer arrives, so the sweep itself has nothing to wait for.
  useEffect(() => { if (near) shown.forEach((id) => { new Image().src = thumbUrl(id) }) }, [near, shown.join()])
  return <span className="scrub"
    onPointerEnter={(event) => { if (event.pointerType === 'mouse') onNear?.() }}
    onPointerMove={(event) => {
      if (event.pointerType !== 'mouse') return
      const box = event.currentTarget.getBoundingClientRect()
      setAt(Math.min(0.999, Math.max(0, (event.clientX - box.left) / box.width)))
    }}
    onPointerLeave={() => setAt(null)}>
    {children}
    {at !== null && shown.length > 1 && <>
      <img className="scrub-photo" src={thumbUrl(shown[Math.floor(at * shown.length)]!)} alt="" draggable={false} />
      <span className="scrub-ticks" aria-hidden="true">{shown.map((id, i) => <i key={id} className={i === Math.floor(at * shown.length) ? 'on' : undefined} />)}</span>
    </>}
  </span>
}
