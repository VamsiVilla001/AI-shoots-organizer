import { useEffect, useRef, useState } from 'react'
import { setRouteAsker } from '../route'

interface Question {
  text: string
  action: string
  danger: boolean
  answer: (yes: boolean) => void
}

let show: ((question: Question) => void) | null = null

/**
 * Asks before something is lost. The first line of `text` is the question and the rest says what
 * happens; `action` names the button that does it.
 */
export function confirmAction(text: string, action: string, danger = true): Promise<boolean> {
  return new Promise((answer) => {
    if (show) show({ text, action, danger, answer })
    else answer(window.confirm(text))
  })
}

export function ConfirmHost() {
  const [question, setQuestion] = useState<Question | null>(null)
  const dialog = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    show = setQuestion
    setRouteAsker((text) => confirmAction(text, 'Leave without saving'))
    return () => { show = null }
  }, [])
  useEffect(() => {
    if (!question) return
    const before = document.activeElement as HTMLElement | null
    dialog.current?.showModal()
    return () => { if (before?.isConnected) before.focus() }
  }, [question])
  if (!question) return null

  const answer = (yes: boolean) => {
    setQuestion(null)
    question.answer(yes)
  }
  // "Delete “Aarav”? This removes…" and "Delete “Aarav”?\nThis removes…" read the same way.
  const split = question.text.search(/\?(\s|$)/)
  const title = split < 0 ? question.text : question.text.slice(0, split + 1)
  const body = split < 0 ? '' : question.text.slice(split + 1).trim()
  return <dialog ref={dialog} className="pw-dialog confirm-dialog" aria-labelledby="confirm-title" aria-describedby="confirm-body"
    onCancel={(event) => { event.preventDefault(); answer(false) }}
    onMouseDown={(event) => { if (event.target === event.currentTarget) answer(false) }}>
    <h2 id="confirm-title">{title}</h2>
    {body && <p id="confirm-body">{body}</p>}
    <div className="pw-dialog-actions">
      {/* Where something is lost, Enter must not be the way to lose it. */}
      <button autoFocus={question.danger} onClick={() => answer(false)}>Cancel</button>
      <button autoFocus={!question.danger} className={question.danger ? 'danger solid' : 'primary'} onClick={() => answer(true)}>{question.action}</button>
    </div>
  </dialog>
}
