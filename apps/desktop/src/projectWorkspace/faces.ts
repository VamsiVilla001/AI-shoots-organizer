import type { ClusterSummary } from '@skwad/shared-types'

export interface NamedPerson {
  personId: number
  name: string
  faceCount: number
  clusterIds: number[]
  cover: ClusterSummary
}

export interface FaceSummary {
  /** One per distinct unknown person, most faces first. */
  unnamed: ClusterSummary[]
  /** Named people, with clusters named the same person folded into one. */
  people: NamedPerson[]
  total: number
  done: number
}

/** What the "Name faces" step shows: one card per person, never one per photo or per cluster. */
export function summariseFaces(clusters: ClusterSummary[]): FaceSummary {
  const unnamed: ClusterSummary[] = []
  const byPerson = new Map<number, NamedPerson>()
  for (const cluster of clusters) {
    if (cluster.status !== 'named' || cluster.personId === null) {
      unnamed.push(cluster)
      continue
    }
    const existing = byPerson.get(cluster.personId)
    if (existing) {
      existing.faceCount += cluster.faceCount
      existing.clusterIds.push(cluster.id)
      if (cluster.faceCount > existing.cover.faceCount) existing.cover = cluster
    } else {
      byPerson.set(cluster.personId, {
        personId: cluster.personId,
        name: cluster.personName ?? cluster.label,
        faceCount: cluster.faceCount,
        clusterIds: [cluster.id],
        cover: cluster,
      })
    }
  }
  const people = [...byPerson.values()]
  return { unnamed, people, total: unnamed.length + people.length, done: people.length }
}

export function nameStatus(summary: FaceSummary): 'none' | 'working' | 'finished' {
  if (summary.total === 0) return 'none'
  return summary.unnamed.length === 0 ? 'finished' : 'working'
}
