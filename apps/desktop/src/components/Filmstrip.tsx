import { useEffect, useRef } from 'react'
import { thumbUrl } from '../media'

/** How far either side of the current file is drawn; a long folder has thousands. */
const REACH = 40

/** The files on the list this preview came from, to jump about in. */
export function Filmstrip({ ids, current, onShow }: { ids: number[]; current: number; onShow: (id: number) => void }) {
  const strip = useRef<HTMLDivElement>(null)
  const at = ids.indexOf(current)
  const from = Math.max(0, at - REACH)
  useEffect(() => {
    const box = strip.current, here = box?.querySelector<HTMLElement>('[aria-current="true"]')
    if (box && here) box.scrollLeft = here.offsetLeft - box.clientWidth / 2 + here.offsetWidth / 2
  }, [current])
  return <div className="filmstrip" ref={strip} role="group" aria-label="Files in this list"
    onWheel={(event) => { if (strip.current && event.deltaY) strip.current.scrollLeft += event.deltaY }}>
    {ids.slice(from, at + REACH + 1).map((id, i) => <button type="button" key={id} tabIndex={-1} aria-current={id === current} aria-label={`File ${from + i + 1}`} onClick={() => onShow(id)}>
      <img src={thumbUrl(id)} alt="" loading="lazy" draggable={false} />
    </button>)}
  </div>
}
