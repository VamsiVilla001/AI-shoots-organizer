import { useQuery } from '@tanstack/react-query'
import * as api from '../api'
import { FaceCrop } from './FaceCrop'

/** The face a person is known by, wherever they are named, or in one folder. Their initial stands in until it loads. */
export function PersonFace({ personId, folderId = null, name, padding }: { personId: number | null; folderId?: number | null; name: string; padding?: number }) {
  const faces = useQuery({ queryKey: ['person-face', personId, folderId], queryFn: () => api.listFaces({ personId, shootId: folderId, limit: 1 }), staleTime: 60_000, enabled: personId !== null })
  const face = faces.data?.[0]
  return <span className="person-face" aria-hidden="true">
    {face ? <FaceCrop mediaId={face.mediaId} bbox={face.bbox} frameTime={face.frameTime} padding={padding} /> : <span className="person-initial">{name.trim().charAt(0).toUpperCase() || '?'}</span>}
  </span>
}
