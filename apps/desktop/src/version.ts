/**
 * Telling a client and its server apart by version. The API version only
 * blocks a hard break; a server that gained a command this app does not know
 * still connects, so the build versions are compared too and the person is
 * told which side needs updating.
 */

export interface VersionGap {
  kind: 'clientOlder' | 'serverOlder' | 'different'
  client: string
  server: string
}

const SEMVER = /^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+.*)?$/

/** Semver order: negative when `a` is older, 0 when equal, positive when newer. NaN when either is not semver. */
export function compareVersions(a: string, b: string): number {
  const x = SEMVER.exec(a.trim())
  const y = SEMVER.exec(b.trim())
  if (!x || !y) return Number.NaN
  for (let i = 1; i <= 3; i++) {
    const d = Number(x[i]) - Number(y[i])
    if (d !== 0) return d
  }
  // A release is newer than any of its pre-releases.
  if (!x[4] || !y[4]) return (x[4] ? -1 : 0) - (y[4] ? -1 : 0)
  const p = x[4].split('.')
  const q = y[4].split('.')
  for (let i = 0; i < Math.max(p.length, q.length); i++) {
    if (p[i] === undefined) return -1
    if (q[i] === undefined) return 1
    const numeric = /^\d+$/.test(p[i]) && /^\d+$/.test(q[i])
    const d = numeric ? Number(p[i]) - Number(q[i]) : p[i] < q[i] ? -1 : p[i] > q[i] ? 1 : 0
    if (d !== 0) return d
  }
  return 0
}

/** Null when both sides run the same build, or the server did not say. */
export function versionGap(client: string, server: string | undefined): VersionGap | null {
  if (!server || server === client) return null
  const order = compareVersions(client, server)
  if (order === 0) return null
  const kind = Number.isNaN(order) ? 'different' : order < 0 ? 'clientOlder' : 'serverOlder'
  return { kind, client, server }
}

export function versionGapMessage(gap: VersionGap): string {
  const both = `This app is ${gap.client}; the server is ${gap.server}.`
  switch (gap.kind) {
    case 'clientOlder':
      return `This app is older than the server. ${both} Some features will be missing or fail until you install the new SKWAD app.`
    case 'serverOlder':
      return `The server is older than this app. ${both} Ask whoever runs the server to update it.`
    default:
      return `This app and the server are different builds. ${both} Install the SKWAD app that matches the server.`
  }
}
