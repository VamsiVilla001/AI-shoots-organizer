import { goHash } from '../route'
import { useUi } from '../store'
import { Icon, type IconName } from './Icon'

const LEVEL_ICON: Record<string, IconName> = { success: 'success', error: 'error', info: 'info' }

export function Notices() {
  const notices = useUi((s) => s.notices)
  const dismiss = useUi((s) => s.dismissNotice)

  return (
    <div className="notices" role="status" aria-live="polite">
      {notices.map((notice) => (
        <div
          key={notice.id}
          className={`notice ${notice.level}`}
        >
          <Icon name={LEVEL_ICON[notice.level] ?? 'info'} />
          <span>{notice.message}</span>
          {notice.to && <button type="button" className="small" onClick={() => goHash(notice.to!)}>View</button>}
          <button type="button" className="notice-close" aria-label="Dismiss" onClick={() => dismiss(notice.id)}><Icon name="close" /></button>
        </div>
      ))}
    </div>
  )
}
