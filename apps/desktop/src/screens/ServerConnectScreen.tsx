/**
 * Where a browser build (or a client installation not yet reaching its
 * server) says which SKWAD server it belongs to. Replaces the database setup
 * screen for clients: they hold a server address, never database credentials.
 *
 * A desktop client checks the server's certificate first. One no public
 * authority vouches for, and that this computer has not been told to trust,
 * is shown with its fingerprint for the person to compare before anything
 * connects (see `CertificatePrompt`).
 */

import { useState } from 'react'
import type { ServerCertificate } from '@skwad/shared-types'
import * as api from '../api'
import { CertificatePrompt, needsConfirmation } from '../components/CertificatePrompt'
import { connectThroughRelay, connectToServer, createTauriTransport, defaultServerUrl } from '../transport'

type Props = {
  onConnected: () => void
  /**
   * Set for a client installation of the desktop app: the address it was
   * configured with, the reason it could not be reached, and the fact that
   * a changed address is kept by the desktop for the next launch.
   */
  desktop?: { serverUrl: string; problem: string | null }
}

export function ServerConnectScreen({ onConnected, desktop }: Props) {
  const [url, setUrl] = useState(desktop?.serverUrl ?? defaultServerUrl())
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(desktop?.problem ?? null)
  const [unconfirmed, setUnconfirmed] = useState<ServerCertificate | null>(null)

  const connect = async (trusted: ServerCertificate | null = null) => {
    setBusy(true)
    setError(null)
    try {
      if (desktop) {
        if (!trusted) {
          const certificate = await api.checkServerCertificate(url)
          if (needsConfirmation(certificate)) {
            setUnconfirmed(certificate)
            return
          }
        }
        // The library comes from the server, through the relay that checks
        // its certificate; this machine's own commands (its worker, its
        // settings) stay on the desktop IPC underneath.
        await api.setServerUrl(url, trusted?.fingerprint ?? null)
        await connectThroughRelay(url, createTauriTransport())
      } else {
        await connectToServer(url)
      }
      setUnconfirmed(null)
      onConnected()
    } catch (e) {
      setError(String((e as Error).message ?? e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="auth-shell">
      <form
        className="auth-card"
        onSubmit={(e) => {
          e.preventDefault()
          void connect()
        }}
      >
        <h1>{desktop ? 'Cannot reach the SKWAD server' : 'Connect to a SKWAD server'}</h1>
        <p className="hint">
          {desktop
            ? 'This machine is set up as a client of a server. Check the address, and that the server is running.'
            : 'The server owns the library. This machine only needs its address — sign in with your usual account once connected.'}
        </p>
        <label className="field">
          <span>Server address</span>
          <input
            type="url"
            value={url}
            placeholder="https://studio-pc:8420"
            onChange={(e) => {
              setUrl(e.target.value)
              setUnconfirmed(null)
            }}
            autoFocus
          />
        </label>
        {error && <div className="auth-error">{error}</div>}
        {unconfirmed ? (
          <CertificatePrompt
            certificate={unconfirmed}
            busy={busy}
            onTrust={() => void connect(unconfirmed)}
            onCancel={() => setUnconfirmed(null)}
          />
        ) : (
          <button className="primary" type="submit" disabled={busy || !url.trim()}>
            {busy ? 'Checking…' : desktop ? 'Retry' : 'Connect'}
          </button>
        )}
        {desktop && (
          <button
            type="button"
            className="ghost"
            disabled={busy}
            onClick={() => {
              void api
                .setServerUrl(null)
                .then(() => api.restartForClientChange())
                .catch((e) => setError(String((e as Error).message ?? e)))
            }}
          >
            Use a library on this machine instead
          </button>
        )}
      </form>
    </div>
  )
}
