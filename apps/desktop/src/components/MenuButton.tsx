import { useRef, useState } from 'react'
import { Icon, type IconName } from './Icon'
import { useMenuKeys } from './useMenuKeys'

export interface MenuItem {
  label: string
  run: () => void
  danger?: boolean
}

function Menu({ items, at, label, onClose }: { items: MenuItem[]; at: DOMRect; label: string; onClose: () => void }) {
  const menu = useMenuKeys<HTMLDivElement>(onClose)
  const below = at.bottom + items.length * 32 + 20 < window.innerHeight
  return <div className="pw-context-layer" onClick={(event) => { event.stopPropagation(); onClose() }} onContextMenu={(event) => { event.preventDefault(); onClose() }}>
    <div ref={menu} role="menu" aria-label={label} className="pw-context-menu" onClick={(event) => event.stopPropagation()}
      style={{ left: Math.max(8, Math.min(at.right - 220, window.innerWidth - 228)), ...(below ? { top: at.bottom + 4 } : { bottom: window.innerHeight - at.top + 4 }) }}>
      {items.map((item) => <button key={item.label} type="button" role="menuitem" className={item.danger ? 'danger' : undefined} onClick={() => { onClose(); item.run() }}>{item.label}</button>)}
    </div>
  </div>
}

/** A button that opens a short list of less common actions. */
export function MenuButton({ label, icon = 'more', items, className, text }: { label: string; icon?: IconName; items: MenuItem[]; className?: string; text?: string }) {
  const button = useRef<HTMLButtonElement>(null)
  const [at, setAt] = useState<DOMRect | null>(null)
  return <>
    <button ref={button} type="button" className={`${text ? '' : 'icon-button '}${className ?? ''}`} aria-haspopup="menu" aria-expanded={at !== null} aria-label={label} title={label}
      onClick={(event) => { event.stopPropagation(); setAt(button.current!.getBoundingClientRect()) }}>{text ?? <Icon name={icon} />}</button>
    {at && <Menu items={items} at={at} label={label} onClose={() => setAt(null)} />}
  </>
}
