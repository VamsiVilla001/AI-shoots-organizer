import { useEffect, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { restartEventBridge } from './eventBridge'
import * as api from './api'
import { setMediaBase } from './media'
import { clientConnectProblem, transportReady } from './transport'
import { ServerConnectScreen } from './screens/ServerConnectScreen'
import { useUi } from './store'
import { Notices } from './components/Notices'
import { MediaViewer } from './components/MediaViewer'
import { DatabaseSetupScreen } from './screens/DatabaseSetupScreen'
import { AuthScreen } from './screens/AuthScreen'
import { ProjectWorkspace } from './projectWorkspace/ProjectWorkspace'
import { ExportProgressCard } from './projectWorkspace/exportProgressCard'
import { FolderBrowserHost } from './components/FolderBrowser'

export default function App() {
  // A browser build with no server chosen yet has nothing to talk to; the
  // connect screen picks one and the rest of the app boots from there.
  const [connected, setConnected] = useState(transportReady())
  const queryClient = useQueryClient()
  if (!connected) {
    return (
      <ServerConnectScreen
        onConnected={() => {
          setConnected(true)
          restartEventBridge(queryClient).catch((e) => console.error('event bridge failed to start', e))
        }}
      />
    )
  }
  return <ConnectedApp />
}

function ConnectedApp() {
  const queryClient = useQueryClient()
  const theme = useUi((s) => s.theme)
  const viewerMediaId = useUi((s) => s.viewerMediaId)
  const viewerPreferVideoFaces = useUi((s) => s.viewerPreferVideoFaces)

  useEffect(() => {
    document.documentElement.dataset.theme = theme
    document.documentElement.classList.toggle('dark', theme === 'dark')
  }, [theme])

  // Asked before anything else. When the library database could not be opened
  // there is no application state, so every other command fails — including the
  // session check below, which would otherwise land on the sign-in screen and
  // give no clue that the real problem is the database.
  const startup = useQuery({
    queryKey: ['startupStatus'],
    queryFn: api.startupStatus,
    staleTime: Infinity,
    retry: false,
  })
  const ready = startup.data?.kind === 'ready'

  const session = useQuery({
    queryKey: ['catalogueSession'],
    queryFn: api.catalogueSessionStatus,
    enabled: ready,
  })
  const info = useQuery({
    queryKey: ['appInfo'],
    queryFn: api.appInfo,
    staleTime: Infinity,
    enabled: ready && session.data?.authenticatedOnce === true,
  })

  useEffect(() => {
    if (info.data) setMediaBase(info.data.mediaUrlBase)
  }, [info.data])

  if (startup.isPending) {
    return <div className="auth-shell"><div className="auth-loading">Loading SKWAD…</div></div>
  }

  // A client installation whose server could not be reached at boot: the
  // desktop IPC is up, the library is not. Once it connects, the startup
  // question is asked again over the server and answers "ready".
  if (startup.data?.kind === 'client') {
    const problem = clientConnectProblem()
    return (
      <>
        <ServerConnectScreen
          desktop={{ serverUrl: problem?.serverUrl ?? startup.data.serverUrl, problem: problem?.message ?? null }}
          onConnected={() => {
            restartEventBridge(queryClient).catch((e) => console.error('event bridge failed to start', e))
            queryClient.invalidateQueries({ queryKey: ['startupStatus'] })
          }}
        />
        <Notices />
      </>
    )
  }

  if (startup.data?.kind === 'needsDatabase') {
    return (
      <>
        <DatabaseSetupScreen
          initial={startup.data.settings}
          problem={{ title: startup.data.title, detail: startup.data.detail }}
        />
        <Notices />
      </>
    )
  }

  if (session.isPending) {
    return <div className="auth-shell"><div className="auth-loading">Loading SKWAD…</div></div>
  }

  if (!session.data?.authenticatedOnce) {
    return <><AuthScreen /><Notices /></>
  }

  const accountId = session.data.accountId ?? session.data.email ?? 'local'
  return <><ProjectWorkspace key={accountId} accountId={accountId} />
    {viewerMediaId !== null && <MediaViewer mediaId={viewerMediaId} preferVideoFaces={viewerPreferVideoFaces} />}<ExportProgressCard /><FolderBrowserHost /><Notices /></>
}
