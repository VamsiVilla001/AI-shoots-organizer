import { confirmAction } from '../components/ConfirmHost'
import { useEffect, useRef, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { CardImportStatus } from '@skwad/shared-types'
import * as api from '../api'
import { pickFolder, pickLocalFolder } from '../pickers'

/**
 * Add media, from a camera card.
 *
 * This computer copies the card. "Safe to format" is printed in exactly one place, below, and only
 * when the copying code says the import is released; every other state with a card involved says
 * "Do not format". Making the shoot is the last step and is safe to repeat: the server answers a
 * repeated batch id with the shoot it already made.
 */
export function CardImport({ onClose, onCreated }: { onClose: () => void; onCreated: (id: number) => void }) {
  const client = useQueryClient()
  const settings = useQuery({ queryKey: ['settings'], queryFn: api.getSettings })
  const status = useQuery({
    queryKey: ['card-import'],
    queryFn: api.cardImportStatus,
    refetchInterval: query => (query.state.data?.state === 'copying' ? 1000 : false),
  })
  const [card, setCard] = useState('')
  const [name, setName] = useState('')
  const [copy1, setCopy1] = useState<string | null>(null)
  const [copy2, setCopy2] = useState<string | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const registering = useRef(false)
  const [attempt, setAttempt] = useState(0)

  const current = status.data
  const first = copy1 ?? settings.data?.cardCopy1Root ?? ''
  const second = copy2 ?? settings.data?.cardCopy2Root ?? ''
  const refresh = () => client.invalidateQueries({ queryKey: ['card-import'] })

  // A released import is finished except for the shoot. Make it, once, and only then forget it.
  useEffect(() => {
    if (current?.state !== 'released' || !current.batchId || !current.sourcePath || registering.current) return
    registering.current = true
    setError('')
    api
      .createShoot(current.name ?? 'Card import', current.sourcePath, current.batchId, true)
      .then(async shoot => {
        await api.cardImportClear()
        await client.invalidateQueries({ queryKey: ['shoots'] })
        await refresh()
        onCreated(shoot.id)
      })
      .catch(e => setError(`The copies are safe, but the shoot was not made: ${String(e)}`))
      .finally(() => { registering.current = false })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [current?.state, current?.batchId, attempt])

  const run = async (action: () => Promise<unknown>) => {
    setBusy(true); setError('')
    try { await action(); await refresh() } catch (e) { setError(String(e)) } finally { setBusy(false) }
  }

  const pickCard = async () => {
    const picked = await pickLocalFolder('Choose the camera card')
    if (picked === null) return
    setCard(picked)
    if (!name) setName(picked.replaceAll('\\', '/').split('/').filter(Boolean).pop() ?? '')
  }

  const start = () => run(() => api.cardImportStart({
    name: name.trim(),
    card: card.trim(),
    copy1Root: first.trim(),
    copy2Root: second.trim(),
    // The administrator's approval, with the pair it was given for. It only counts for that pair.
    storageApproval: settings.data?.cardStorageApproved && settings.data.cardCopy1Root && settings.data.cardCopy2Root
      ? { copy1: settings.data.cardCopy1Root, copy2: settings.data.cardCopy2Root }
      : null,
  }))

  if (current && current.state !== 'idle') return <ImportProgress status={current} error={error} busy={busy}
    onResume={() => void run(api.cardImportResume)} onStop={() => void run(api.cardImportCancel)}
    onDiscard={async () => { if (await confirmAction('Forget this import? The copies already made stay where they are. Do not format the card.', 'Forget import')) void run(api.cardImportClear) }}
    onRetry={() => setAttempt(n => n + 1)} onClose={onClose} />

  return <form onSubmit={e => { e.preventDefault(); void start() }}>
    <p>The card is copied to two places and only read, never changed. SKWAD tells you when it is safe to format it.</p>
    <label className="field">Camera card<div className="actions"><input required autoFocus value={card} disabled={busy} onChange={e => setCard(e.target.value)} placeholder="Select the card or its folder" /><button type="button" disabled={busy} onClick={() => void pickCard().catch(e => setError(String(e)))}>Browse</button></div></label>
    <label className="field">Name<input required value={name} disabled={busy} onChange={e => setName(e.target.value)} placeholder="e.g. BGIS 2026 Day 1" /></label>
    <label className="field">Copy 1 of 2: a shared folder the server reads<div className="actions"><input required value={first} disabled={busy} onChange={e => setCopy1(e.target.value)} placeholder="A folder on the footage share" /><button type="button" disabled={busy} onClick={() => void pickFolder('Choose where the first copy goes').then(p => { if (p !== null) setCopy1(p) }).catch(e => setError(String(e)))}>Browse</button></div></label>
    <label className="field">Copy 2 of 2: a different drive<div className="actions"><input required value={second} disabled={busy} onChange={e => setCopy2(e.target.value)} placeholder="A folder on another drive" /><button type="button" disabled={busy} onClick={() => void pickLocalFolder('Choose where the second copy goes').then(p => { if (p !== null) setCopy2(p) }).catch(e => setError(String(e)))}>Browse</button></div></label>
    <p className="pw-help">Both copies are read back and compared with the card before it is called safe. They must be on separate storage.</p>
    {error && <p className="pw-error" role="alert">{error}</p>}
    <div className="pw-dialog-actions"><button type="button" disabled={busy} onClick={onClose}>Cancel</button><button className="primary" disabled={busy || !card.trim() || !name.trim() || !first.trim() || !second.trim()}>{busy ? 'Starting…' : 'Copy card'}</button></div>
  </form>
}

function ImportProgress({ status, error, busy, onResume, onStop, onDiscard, onRetry, onClose }: {
  status: CardImportStatus; error: string; busy: boolean
  onResume: () => void; onStop: () => void; onDiscard: () => void; onRetry: () => void; onClose: () => void
}) {
  const total = status.filesTotal
  return <div>
    <p><strong>{status.name ?? 'Card import'}</strong></p>
    {status.state === 'copying' && <>
      <p role="status"><strong>Keep the card in.</strong> {status.message}</p>
      <p>First copy {status.copy1Done} of {total} · second copy {status.copy2Done} of {total}</p>
    </>}
    {status.state === 'released' && <>
      {/* The one place this sentence is shown. */}
      <h3 role="status">Safe to format the card</h3>
      <p>Both copies were read back from disk and matched the card, file by file.</p>
      <p>{error ? 'The shoot has not been made yet.' : 'Adding it to the library…'}</p>
    </>}
    {status.state === 'doNotFormat' && <>
      <h3 role="alert">Do not format the card</h3>
      <p>{status.message}</p>
    </>}
    {error && <p className="pw-error" role="alert">{error}</p>}
    <div className="pw-dialog-actions">
      {status.state === 'copying' && <button type="button" disabled={busy} onClick={onStop}>Stop</button>}
      {status.state === 'doNotFormat' && <><button type="button" disabled={busy} onClick={onDiscard}>Forget this import</button><button className="primary" type="button" disabled={busy} onClick={onResume}>Resume</button></>}
      {status.state === 'released' && error && <button className="primary" type="button" onClick={onRetry}>Try again</button>}
      <button type="button" onClick={onClose}>Close</button>
    </div>
  </div>
}
