import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from 'react'
import { useQuery } from '@tanstack/react-query'
import * as api from '../api'
import { formatHash, goHash, type View } from '../route'
import { useUi } from '../store'
import { Icon, type IconName } from '../components/Icon'
import { PersonFace } from '../components/PersonFace'

interface Command {
  group: string
  label: string
  hint?: string
  hash?: string
  run?: () => void
  icon?: IconName
  personId?: number
}

const LIMIT = 8

/** Ctrl+K: any page, folder or person by name, or a file search. */
export function CommandPalette({ isAdmin, recent, onClose, onShortcuts }: { isAdmin: boolean; recent: string[]; onClose: () => void; onShortcuts: () => void }) {
  const [text, setText] = useState('')
  const [index, setIndex] = useState(0)
  const list = useRef<HTMLDivElement>(null)
  const toggleTheme = useUi((s) => s.toggleTheme)
  const shoots = useQuery({ queryKey: ['shoots'], queryFn: api.listShoots })
  const people = useQuery({ queryKey: ['people', null], queryFn: () => api.listPeople(null) })

  useEffect(() => {
    const before = document.activeElement as HTMLElement | null
    return () => before?.focus()
  }, [])

  const page = (label: string, view: View, icon: IconName = 'next'): Command => ({ group: 'Go to', label, hash: formatHash(view), icon })
  const pages: Command[] = [
    page('Loaded media', { name: 'stage', stage: 'loaded' }, 'folder'),
    page('Processing', { name: 'stage', stage: 'processing' }, 'processing'),
    page('Processed', { name: 'stage', stage: 'processed' }, 'success'),
    page('All media', { name: 'folder', shootId: null }, 'albums'),
    page('Reference people', { name: 'reference', personId: null }, 'players'),
    page('Settings', { name: 'settings', tab: 'general' }, 'settings'),
    page('Catalogue exchange', { name: 'settings', tab: 'catalogues' }, 'catalogues'),
    page('Profile', { name: 'profile' }, 'profile'),
    ...(isAdmin ? [page('Admin', { name: 'admin' }, 'admin')] : []),
    { group: 'Actions', label: 'Switch light or dark mode', run: toggleTheme, icon: 'sun' },
    { group: 'Actions', label: 'Keyboard shortcuts', hint: '?', run: onShortcuts, icon: 'info' },
  ]
  const folders: Command[] = (shoots.data ?? []).map((shoot) => ({
    group: 'Folders',
    icon: 'folder',
    label: shoot.name,
    hint: shoot.status === 'completed' ? 'Name faces' : 'Open files',
    hash: formatHash(shoot.status === 'completed' ? { name: 'tag', shootId: shoot.id, step: 'faces' } : { name: 'folder', shootId: shoot.id }),
  }))
  const persons: Command[] = (people.data ?? []).map((person) => ({
    group: 'People',
    personId: person.id,
    label: person.name,
    hint: `${person.mediaCount} file${person.mediaCount === 1 ? '' : 's'}`,
    hash: formatHash({ name: 'person', personId: person.id }),
  }))

  const needle = text.trim().toLocaleLowerCase()
  const match = (items: Command[]) => items.filter((item) => item.label.toLocaleLowerCase().includes(needle))
  const known = [...folders, ...persons, ...pages]
  const commands: Command[] = needle
    ? [
        ...match(pages),
        ...match(folders).slice(0, LIMIT),
        ...match(persons).slice(0, LIMIT),
        { group: 'Files', icon: 'search', label: `Search files for “${text.trim()}”`, hash: formatHash({ name: 'folder', shootId: null }, { q: text.trim() }) },
      ]
    : [
        ...recent.flatMap((hash) => {
          const found = known.find((item) => item.hash === hash)
          return found ? [{ ...found, group: 'Recent' }] : []
        }),
        ...pages,
      ]
  const active = Math.min(index, commands.length - 1)

  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' })
  }, [active])

  const choose = (command: Command) => {
    onClose()
    if (command.hash) goHash(command.hash)
    else command.run?.()
  }
  const onKey = (event: ReactKeyboardEvent) => {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      setIndex((active + (event.key === 'ArrowDown' ? 1 : commands.length - 1)) % commands.length)
    } else if (event.key === 'Enter' && commands[active]) {
      event.preventDefault()
      choose(commands[active])
    } else if (event.key === 'Escape') {
      event.stopPropagation()
      onClose()
    } else if (event.key === 'Tab') {
      event.preventDefault()
    }
  }

  return <div className="pw-palette-layer" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose() }}>
    <div className="pw-palette" role="dialog" aria-modal="true" aria-label="Search and go to">
      <input autoFocus role="combobox" aria-expanded aria-controls="palette-list" aria-activedescendant={`palette-${active}`} aria-label="Search pages, folders and people" placeholder="Search pages, folders, people…" value={text} onChange={(event) => { setText(event.target.value); setIndex(0) }} onKeyDown={onKey} />
      <div className="pw-palette-list" id="palette-list" role="listbox" ref={list}>
        {commands.map((command, i) => <div key={`${command.group}-${command.hash ?? command.label}`}>
          {command.group !== commands[i - 1]?.group && <p className="pw-palette-group">{command.group}</p>}
          <button type="button" id={`palette-${i}`} role="option" aria-selected={i === active} tabIndex={-1} onMouseMove={() => setIndex(i)} onClick={() => choose(command)}>{command.personId ? <PersonFace personId={command.personId} name={command.label} /> : <Icon name={command.icon ?? 'next'} />}<span>{command.label}</span>{command.hint && <small>{command.hint}</small>}</button>
        </div>)}
      </div>
    </div>
  </div>
}
