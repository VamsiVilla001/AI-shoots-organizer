/**
 * Asks for a NAS login when the server cannot open files on a network share.
 *
 * The server says which share failed (`skwad://share-login-needed`); this
 * popup sends the user name and password to the server, which signs its own
 * Windows account in and saves the login there (`connect_share`). Nothing is
 * kept here: the password is cleared from the form as soon as it is sent.
 */

import { useState, type FormEvent } from 'react'
import { useMutation } from '@tanstack/react-query'
import * as api from '../api'
import { useUi } from '../store'
import { Modal } from './Modal'

export function ShareLoginHost() {
  const request = useUi((s) => s.shareLogin)
  if (!request) return null
  // A new share gets a fresh, empty form.
  return <ShareLoginDialog key={`${request.host}\\${request.share}`} {...request} />
}

function ShareLoginDialog({ host, share, shootIds }: { host: string; share: string; shootIds: number[] }) {
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [error, setError] = useState<string | null>(null)
  const close = useUi((s) => s.closeShareLogin)
  const notice = useUi((s) => s.pushNotice)
  const path = `\\\\${host}\\${share}`

  const connect = useMutation({
    mutationFn: (login: { username: string; password: string }) =>
      api.connectShare(host, share, login.username, login.password),
    onSuccess: async (saved) => {
      close(false)
      // The files that failed for want of the login go back in the queue.
      await Promise.all(shootIds.map((id) => api.resumeProcessing(id).catch(() => 0)))
      notice(
        saved
          ? { level: 'success', message: `Signed in to ${path}. The files that failed are being processed again.` }
          : {
              level: 'warn',
              message: `Signed in to ${path}, but Windows could not save the login, so you will be asked again after the server restarts.`,
            },
      )
    },
    onError: (e) => setError(e instanceof Error ? e.message : String(e)),
  })

  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (!username.trim() || connect.isPending) return
    setError(null)
    connect.mutate({ username: username.trim(), password })
    setPassword('')
  }

  return (
    <Modal title="Sign in to the NAS" onClose={() => close(true)}>
      {/* `contents`: the fields keep the dialog's own spacing; the form adds Enter-to-submit. */}
      <form onSubmit={submit} style={{ display: 'contents' }}>
        <div className="hint">
          The server cannot open files on <strong className="mono">{path}</strong> because it has no login for this
          NAS. Enter a NAS account that can read these files. Windows on the server saves it, so processing keeps
          working after a restart.
        </div>
        <label className="field">
          <span>NAS user name</span>
          <input
            autoFocus
            autoComplete="off"
            value={username}
            onChange={(e) => setUsername(e.target.value)}
            disabled={connect.isPending}
          />
        </label>
        <label className="field">
          <span>Password</span>
          <input
            type="password"
            autoComplete="off"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            disabled={connect.isPending}
          />
        </label>
        {error && (
          <div role="alert" style={{ color: 'var(--danger)', fontSize: 13 }}>
            {error}
          </div>
        )}
        <div className="buttons">
          <button type="button" onClick={() => close(true)} disabled={connect.isPending}>
            Not now
          </button>
          <button type="submit" className="primary" disabled={!username.trim() || connect.isPending}>
            {connect.isPending ? 'Signing in…' : 'Sign in'}
          </button>
        </div>
      </form>
    </Modal>
  )
}
