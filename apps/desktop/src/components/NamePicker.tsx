import { useId, useRef, useState, type KeyboardEvent, type RefObject } from 'react'
import type { PersonSummary } from '@skwad/shared-types'
import { PersonFace } from './PersonFace'

interface Option {
  key: string
  personId: number | null
  name: string
  note: string
}

const MOST = 7

/**
 * Who is this? Type a new name, or pick someone already known by their face. Enter takes what is
 * highlighted; with nothing highlighted it takes what was typed.
 */
export function NamePicker({ value, onChange, onCommit, people, roster = [], disabled, label, placeholder = 'Type a name', inputRef, autoFocus }: {
  value: string
  onChange: (name: string) => void
  onCommit: (name: string) => void
  people: PersonSummary[]
  /** Names from the imported roster that have no face yet. */
  roster?: Array<{ name: string; team: string | null }>
  disabled?: boolean
  label: string
  placeholder?: string
  inputRef?: RefObject<HTMLInputElement>
  autoFocus?: boolean
}) {
  const [open, setOpen] = useState(false)
  const [active, setActive] = useState(-1)
  const listId = useId()
  const own = useRef<HTMLInputElement>(null)
  const input = inputRef ?? own
  const typed = value.trim().toLocaleLowerCase()
  const known = new Set(people.map((person) => person.name.trim().toLocaleLowerCase()))
  const all: Option[] = [
    ...people.map((person) => ({ key: `p${person.id}`, personId: person.id, name: person.name, note: [person.team, `${person.mediaCount} file${person.mediaCount === 1 ? '' : 's'}`].filter(Boolean).join(' · ') })),
    ...roster.filter((entry) => !known.has(entry.name.trim().toLocaleLowerCase())).map((entry) => ({ key: `r${entry.name}`, personId: null, name: entry.name, note: [entry.team, 'roster'].filter(Boolean).join(' · ') })),
  ]
  // Names that start with what was typed come before names that only contain it.
  const rank = (option: Option) => (option.name.toLocaleLowerCase().startsWith(typed) ? 0 : 1)
  const options = all.filter((option) => option.name.toLocaleLowerCase().includes(typed)).sort((a, b) => (typed ? rank(a) - rank(b) : 0)).slice(0, MOST)
  const showing = open && !disabled && options.length > 0

  const choose = (name: string) => {
    setOpen(false)
    setActive(-1)
    onChange(name)
    onCommit(name)
  }
  const onKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if ((event.key === 'ArrowDown' || event.key === 'ArrowUp') && options.length > 0 && !event.altKey) {
      event.preventDefault()
      if (!showing) { setOpen(true); setActive(event.key === 'ArrowDown' ? 0 : options.length - 1); return }
      setActive((current) => (event.key === 'ArrowDown' ? (current + 1) % options.length : (current <= 0 ? options.length : current) - 1))
    } else if (event.key === 'Enter') {
      event.preventDefault()
      const name = showing && active >= 0 ? options[active]!.name : value.trim()
      if (name) choose(name)
    } else if (event.key === 'Escape' && showing) {
      event.preventDefault()
      event.stopPropagation()
      event.nativeEvent.stopImmediatePropagation()
      setOpen(false)
      setActive(-1)
    }
  }
  return <div className="name-picker" onBlur={(event) => { if (!event.currentTarget.contains(event.relatedTarget)) { setOpen(false); setActive(-1) } }}>
    <input ref={input} role="combobox" aria-label={label} aria-expanded={showing} aria-controls={listId} aria-autocomplete="list" aria-activedescendant={showing && active >= 0 ? `${listId}-${active}` : undefined}
      value={value} disabled={disabled} placeholder={placeholder} autoComplete="off" spellCheck={false} autoFocus={autoFocus}
      onClick={() => setOpen(true)} onKeyDown={onKey}
      onChange={(event) => { onChange(event.target.value); setOpen(true); setActive(-1) }} />
    {showing && <div className="name-options" id={listId} role="listbox" aria-label="People already named">
      {options.map((option, i) => <button type="button" role="option" tabIndex={-1} key={option.key} id={`${listId}-${i}`} aria-selected={i === active}
        // The field keeps the keyboard, so typing can go on after a look at the list.
        onMouseDown={(event) => event.preventDefault()} onMouseMove={() => setActive(i)} onClick={() => choose(option.name)}>
        <PersonFace personId={option.personId} name={option.name} /><span><strong>{option.name}</strong><small>{option.note}</small></span>
      </button>)}
    </div>}
  </div>
}
