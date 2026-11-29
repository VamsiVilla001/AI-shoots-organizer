/**
 * Asks the person to compare a server's certificate fingerprint with the one
 * printed on the server PC, before this computer trusts it.
 *
 * An office server makes its own certificate (`skwad-server tls create`),
 * which no public authority vouches for. The app does not add it to the
 * operating system's trust: it pins this one certificate for this one server
 * (`tls_pin.rs`, `relay.rs`). Comparing the fingerprint is what makes that
 * safe, so the prompt says plainly what to compare with and where to get it.
 */

import type { ServerCertificate } from '@skwad/shared-types'

/** Whether a certificate has to be confirmed before this computer uses it. */
export function needsConfirmation(certificate: ServerCertificate): boolean {
  return certificate.https && !certificate.trustedPublicly && !certificate.matchesPin
}

export function CertificatePrompt({
  certificate,
  busy,
  onTrust,
  onCancel,
}: {
  certificate: ServerCertificate
  busy: boolean
  onTrust: () => void
  onCancel: () => void
}) {
  return (
    <div className="certificate-prompt" role="group" aria-labelledby="certificate-prompt-heading">
      <h2 id="certificate-prompt-heading">Check this server's certificate</h2>
      <p className="hint">
        {certificate.url} uses a certificate of its own, which this computer cannot check by itself. Ask
        whoever runs the server for the fingerprint that <code>skwad-server tls show</code> prints there, and
        compare it with this one:
      </p>
      <p className="certificate-fingerprint" style={{ fontFamily: 'monospace', wordBreak: 'break-all' }}>
        {certificate.fingerprint}
      </p>
      <p className="hint">
        Trust it only if every character matches. SKWAD then accepts this certificate from this server and no
        other. If the server's certificate is ever replaced, you are asked again.
      </p>
      <div className="actions">
        <button type="button" className="primary" disabled={busy} onClick={onTrust}>
          The fingerprints match: trust this server
        </button>
        <button type="button" className="ghost" disabled={busy} onClick={onCancel}>
          Cancel
        </button>
      </div>
    </div>
  )
}
