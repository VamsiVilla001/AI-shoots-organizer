import { useEffect } from 'react'
import * as api from '../api'
import { formatBytes, formatCount } from '../media'
import { useUi } from '../store'

/**
 * The corner card for a collection export running in the background. The
 * server runs the whole collection as one job; this is mounted app-wide so
 * its progress and outcome stay visible after the dialog closes and the user
 * navigates away.
 */
export function ExportProgressCard() {
  const job = useUi(s => s.collectionExport)
  const progress = useUi(s => s.exportProgress)
  const setJob = useUi(s => s.setCollectionExport)
  const pushNotice = useUi(s => s.pushNotice)

  // Events can arrive before start returns, or be lost on reconnect.
  // The persisted result distinguishes a stop from a job that finished first.
  const current = progress?.exportId === job?.exportId ? progress : null
  const finished = current?.finished
  useEffect(() => {
    if (!job) return
    let disposed = false
    let timer: ReturnType<typeof setTimeout>
    const check = async () => {
      try {
        const records = await api.listExports(job.shootId)
        if (disposed) return
        const record = records.find(item => item.id === job.exportId)
        if (!record) {
          pushNotice({ level: 'warn', message: 'This export is no longer in recent activity. Check the destination folder.' })
          setJob(null)
          return
        }
        if (record.status !== 'queued' && record.status !== 'running') {
          if (record.status === 'failed') {
            pushNotice({ level: 'error', message: record.error || 'Collection export failed.' })
          } else if (record.status === 'cancelled') {
            pushNotice({ level: 'warn', message: `Export of "${job.collectionName}" stopped. Files already copied were kept.` })
          } else {
            pushNotice({ level: 'success', message: `Exported "${job.collectionName}" to ${record.destination}.` })
          }
          setJob(null)
          return
        }
      } catch { /* Retry after a temporary disconnection. */ }
      if (!disposed) timer = setTimeout(check, 5000)
    }
    timer = setTimeout(check, finished ? 0 : 2000)
    return () => { disposed = true; clearTimeout(timer) }
  }, [job, finished, pushNotice, setJob])

  if (!job) return null

  const done = current ? current.filesDone + current.filesSkipped : 0
  const total = current?.filesTotal ?? 0
  const percent = total > 0 ? Math.min(100, (done / total) * 100) : 0

  return (
    <div className="export-card" role="status" aria-live="polite">
      <div className="export-card-title">
        <strong>Copying "{job.collectionName}"</strong>
        <button
          className="small danger"
          disabled={job.stopping}
          onClick={() => {
            setJob({ ...job, stopping: true })
            void api.cancelCollectionExport(job.exportId).catch(error => {
              if (useUi.getState().collectionExport?.exportId !== job.exportId) return
              setJob({ ...job, stopping: false })
              pushNotice({ level: 'error', message: String(error) })
            })
          }}
        >
          {job.stopping ? 'Stopping…' : 'Stop'}
        </button>
      </div>
      <div className="progress-bar"><div style={{ width: `${percent}%` }} /></div>
      <div className="export-card-meta">
        <span>{formatCount(done)} / {formatCount(total)} files</span>
        <span>{formatBytes(current?.bytesDone ?? 0)}</span>
      </div>
    </div>
  )
}
