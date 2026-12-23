import { useState, useSyncExternalStore } from 'react'
import { serverVersionGap, watchVersionGap } from '../transport'
import { versionGapMessage } from '../version'
import { Icon } from './Icon'

/** Stays up while this app and its server run different builds, until hidden. */
export function VersionNotice() {
  const gap = useSyncExternalStore(watchVersionGap, serverVersionGap)
  const [hidden, setHidden] = useState<string | null>(null)
  const key = gap ? `${gap.client}|${gap.server}` : null
  if (!gap || hidden === key) return null
  return (
    <div className="notice warn version-notice" role="status">
      <Icon name="info" />
      <span>{versionGapMessage(gap)}</span>
      <button type="button" onClick={() => setHidden(key)}>
        Hide
      </button>
    </div>
  )
}
