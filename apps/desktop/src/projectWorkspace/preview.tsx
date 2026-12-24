/// <reference types="vite/client" />
/** Dev-only, separate HTML entry. Never imported by the desktop application.
 * Sample IPC lives entirely in memory and cannot read or alter real media. */
import React from 'react'
import ReactDOM from 'react-dom/client'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { isTauri } from '@tauri-apps/api/core'
import { emit } from '@tauri-apps/api/event'
import { mockIPC } from '@tauri-apps/api/mocks'
import type { AppInfo, Group, Media, MediaQuery, PersonSummary, Project, ShootSummary } from '@skwad/shared-types'
import App from '../App'
import { FIRST_MEDIA, MEDIA_COUNT, facesIn, samplePeople, sizeOf } from './previewPeople'
import { restartEventBridge } from '../eventBridge'
import { bootTransport } from '../transport'
import '../styles.css'
import '../interactive.css'

if (!import.meta.env.DEV || isTauri()) throw new Error('Sample workspace is only available in the development browser.')

// Variations for the end-to-end tests: ?rich (a busy event with drawn people), ?images (thumbnails exist), ?many (a long folder),
// ?admin (an administrator is signed in), ?signedout (nobody is).
const flags = new URLSearchParams(window.location.search)
let signedIn = !flags.has('signedout')
const stamp = '2026-09-10T10:00:00Z'
const shoots: ShootSummary[] = ['BGIS 2026 · Finals', 'Wedding · Ceremony'].map((name, i) => ({ id: i + 1, name, sourcePath: `C:/Sample/${i + 1}`, sharePath: null, status: i === 0 ? 'processing' : 'completed', notes: null, createdAt: stamp, updatedAt: stamp, photoCount: 3, videoCount: 0, faceCount: 0, personCount: 0, unknownClusterCount: 0, pendingJobs: i === 0 ? 1 : 0, failedJobs: 0, processingStartedAt: stamp, scanCompletedAt: stamp, processingCompletedAt: i === 0 ? null : stamp, processingDurationMs: i === 0 ? null : 6000 }))
// A third folder that was added and scanned, and is waiting for Start.
shoots.push({ ...shoots[1], id: 3, name: 'BGIS 2026 · Semi-finals', sourcePath: 'C:/Sample/3', status: 'scanned', pendingJobs: 0, processingCompletedAt: null, processingDurationMs: null })
const media: Media[] = Array.from({ length: 9 }, (_, i) => ({ id: i + 1, shootId: i < 3 ? 1 : i < 6 ? 2 : 3, path: `C:/Sample/frame-${i + 1}.jpg`, filename: `frame-${i + 1}.jpg`, mediaType: 'photo', extension: 'jpg', width: 1920, height: 1080, duration: null, fileSize: 1024000, contentKey: `sample-${i}`, normalizedRelativePath: `frame-${i + 1}.jpg`, capturedAt: stamp, indexedAt: stamp, cameraMake: null, cameraModel: null, lens: null, iso: null, focalLength: null, aperture: null, shutter: null, orientation: 1, thumbnailPath: null, processingStatus: 'analysed', faceCount: 0, personCount: 0, qualityScore: null, sharpnessScore: null, exposureScore: null, perceptualHash: null, duplicateGroupId: null, duplicateCount: 0, isBestShot: true, rating: 0, pickState: 'none', error: null }))
if (flags.has('many')) media.push(...Array.from({ length: 240 }, (_, i) => ({ ...media[3]!, id: 101 + i, path: `C:/Sample/long-${101 + i}.jpg`, filename: `long-${101 + i}.jpg`, normalizedRelativePath: `long-${101 + i}.jpg`, ...(i % 3 === 0 ? { width: 1080, height: 1920 } : {}) })))
if (flags.has('images')) media.forEach(item => { item.thumbnailPath = 'sample' })
// The middle file of the second folder as a video: three frames looked at, a named face in the first, an unnamed one in the second, one of each in the third.
const videoFrames = [0, 5, 10]
if (flags.has('video')) Object.assign(media[4]!, { mediaType: 'video', filename: 'clip-5.mp4', extension: 'mp4', duration: 15 })
const people: PersonSummary[] = [
  { id: 1, name: 'Aarav', team: 'Team Ember', notes: null, coverFaceId: null, faceSampleCount: 3, mediaCount: 3, shootCount: 2, createdAt: stamp, updatedAt: stamp },
  { id: 2, name: 'Meera', team: 'Team Nova', notes: null, coverFaceId: null, faceSampleCount: 2, mediaCount: 2, shootCount: 2, createdAt: stamp, updatedAt: stamp },
]
// Faces found in the second folder: three unknown people, and one person (Aarav) whom clustering split in two.
const cluster = (id: number, over: Record<string, unknown>) => ({ id, shootId: 2, label: `Unknown Person ${id}`, personId: null, status: 'unnamed', faceCount: 6, coverFaceId: id, createdAt: stamp, mediaCount: 5, personName: null, coverMediaId: 4, coverThumbnailPath: null, ...over })
const clusters = [cluster(1, { faceCount: 14, mediaCount: 9 }), cluster(2, {}), cluster(3, { faceCount: 3, mediaCount: 3 }), cluster(4, { personId: 1, personName: 'Aarav', status: 'named', faceCount: 10, mediaCount: 8 }), cluster(5, { personId: 1, personName: 'Aarav', status: 'named', faceCount: 4, mediaCount: 3 })]
const taggedMedia = new Map<number, Set<number>>([[1, new Set([1, 2, 4])], [2, new Set([3, 5])]])
const group = (id: number, shootId: number, name: string): Group => ({ id, shootId, name, folderName: null, notes: null, personId: null, sortOrder: id, mediaCount: 0, photoCount: 0, videoCount: 0, coverMediaId: null, createdAt: stamp, updatedAt: stamp })
const groups = [group(1, 1, 'Finals highlights'), group(2, 2, 'Ceremony')]
const links = new Map<number, Set<number>>([[1, new Set([1, 2, 3])], [2, new Set([4, 5, 6])]])
const libraryKey = 'skwad.sample-library.v1'
try {
  const saved = JSON.parse(localStorage.getItem(libraryKey) ?? 'null') as { groups: Group[]; links: [number, number[]][] } | null
  if (saved && Array.isArray(saved.groups) && Array.isArray(saved.links)) {
    groups.splice(0, groups.length, ...saved.groups)
    links.clear(); saved.links.forEach(([id, ids]) => links.set(id, new Set(ids)))
  }
} catch { /* Sample data can always start fresh. */ }
const persistLibrary = () => localStorage.setItem(libraryKey, JSON.stringify({ groups, links: [...links].map(([id, ids]) => [id, [...ids]]) }))
const summary = (g: Group) => ({ ...g, mediaCount: links.get(g.id)?.size ?? 0, photoCount: links.get(g.id)?.size ?? 0 })
const profile = { userId: 'workspace-preview', email: 'sample@example.test', displayName: 'Sample workspace', avatarUrl: null, jobTitle: 'UI review', organisation: 'Sample data only', location: null, bio: null, createdAt: stamp, updatedAt: stamp }
const projectKey = 'skwad.sample-projects.v3'
const collection = (id: string, projectId: string, name: string, parentId: string | null, sources: Project['collections'][number]['sources'] = []): Project['collections'][number] => ({ id, projectId, name, parentId, notes: null, sortOrder: 0, sources, createdAt: stamp, updatedAt: stamp })
const sampleProjects: Project[] = [
  { id: 'sample-esports', name: 'BGIS 2026', kind: 'Esports tournament', ownerAccountId: profile.userId, ownerEmail: profile.email, organisation: profile.organisation, visibility: 'private', status: 'active', coverMediaId: null, accessRole: 'owner', members: [], shootIds: [], mediaCount: 3, createdAt: stamp, updatedAt: stamp, collections: [
    collection('sample-finals', 'sample-esports', 'Finals highlights', null, [{ shootId: 1, groupId: 1 }]),
    collection('sample-team-entry', 'sample-esports', 'Team Entry', 'sample-finals'),
    collection('sample-team-reveal', 'sample-esports', 'Team Reveal', 'sample-team-entry'),
  ] },
  { id: 'sample-wedding', name: 'Ananya & Rahul', kind: 'Wedding', ownerAccountId: 'another-account', ownerEmail: 'owner@example.test', organisation: profile.organisation, visibility: 'invited', status: 'active', coverMediaId: null, accessRole: 'editor', members: [{ email: profile.email, displayName: profile.displayName, role: 'editor', invitationState: 'accepted' }], shootIds: [], mediaCount: 3, createdAt: stamp, updatedAt: stamp, collections: [collection('sample-ceremony', 'sample-wedding', 'Ceremony', null, [{ shootId: 2, groupId: 2 }])] },
  { id: 'sample-org', name: 'SKWAD League', kind: 'Esports tournament', ownerAccountId: 'league-owner', ownerEmail: 'league@example.test', organisation: profile.organisation, visibility: 'organisation', status: 'active', coverMediaId: null, accessRole: 'viewer', members: [], shootIds: [], mediaCount: 0, createdAt: stamp, updatedAt: stamp, collections: [] },
]
let previewProjects: Project[] = sampleProjects
try { const saved = JSON.parse(localStorage.getItem(projectKey) ?? 'null'); if (Array.isArray(saved)) previewProjects = saved } catch { /* Start from sample projects. */ }
const persistProjects = () => localStorage.setItem(projectKey, JSON.stringify(previewProjects))

// `?card=idle|copying|released|stopped` shows the camera-card import in that state, as if inside the desktop window.
const cardPreview = new URLSearchParams(location.search).get('card')
const cardStatus = (state: string) => ({ state: state === 'stopped' ? 'doNotFormat' : state, batchId: state === 'idle' ? null : '0198a1b2-0000-7000-8000-000000000001', name: state === 'idle' ? null : 'BGIS 2026 Day 1', sourcePath: state === 'idle' ? null : 'D:/ingest/bgis-2026-day-1', filesTotal: 24, copy1Done: state === 'copying' ? 24 : 24, copy2Done: state === 'copying' ? 9 : 24, message: state === 'copying' ? 'Copying. Keep the card in.' : state === 'stopped' ? 'DCIM/100CANON/IMG_0002.CR3 already exists with different content; it is never overwritten' : null })
// ?rich: every photo of folder 2 has people in it, and naming, merging and ignoring change them.
// Five of them are in folder 4 as well.
const richFaces = flags.has('rich') ? [...Array.from({ length: MEDIA_COUNT }, (_, i) => FIRST_MEDIA + i), ...Array.from({ length: 12 }, (_, i) => 2201 + i)].flatMap(mediaId => facesIn(mediaId).filter(face => mediaId < 2201 || face.person.id <= 5).map((face, place) => ({
  id: mediaId * 10 + place, mediaId, shootId: mediaId < 2201 ? 2 : 4, clusterId: 100 + face.person.id, personId: face.person.name ? face.person.id : null as number | null,
  bbox: { x: face.x, y: face.y, w: face.w, h: face.h }, frameTime: null, assignment: face.person.name ? 'confirmed' : 'unknown', recognitionConfidence: face.person.name ? 0.72 + (mediaId % 20) / 100 : null,
  detectionConfidence: 0.95, embeddingDim: 512, quality: 0.8, cropPath: null, createdAt: stamp, mediaPath: `C:/Sample/IMG_${mediaId}.jpg`, mediaFilename: `IMG_${mediaId}.jpg`, mediaType: 'photo', thumbnailPath: 'sample', clusterLabel: `Unknown Person ${face.person.id}`,
}))) : []
// ?rich&opinion: a few names in folder 2 are still suggestions, with what the second model made of them.
if (flags.has('opinion')) [0.12, 0.86, null, 0.31].forEach((same, i) => { const face = richFaces.filter(f => f.shootId === 2 && f.personId !== null)[i * 3]; if (face) Object.assign(face, { assignment: 'suggested', secondOpinion: same }) })
const distinct = (faces: typeof richFaces) => new Set(faces.map(face => face.mediaId)).size
if (flags.has('rich')) {
  shoots.splice(0, shoots.length,
    { ...shoots[0]!, name: 'BGIS 2026 · Grand finals', photoCount: 312, videoCount: 18, pendingJobs: 96 },
    { ...shoots[1]!, name: 'BGIS 2026 · Day 1', photoCount: MEDIA_COUNT, unknownClusterCount: 6, personCount: 8, faceCount: richFaces.filter(f => f.shootId === 2).length },
    { ...shoots[2]!, name: 'Sponsor shoot · Stage', photoCount: 12 },
    { ...shoots[1]!, id: 4, name: 'BGIS 2026 · Rehearsal', photoCount: 126, videoCount: 4, unknownClusterCount: 0, faceCount: 210, processingStartedAt: '2026-09-09T08:10:00Z', processingCompletedAt: '2026-09-09T08:22:00Z', processingDurationMs: 720_000 },
    { ...shoots[1]!, id: 5, name: 'Press day', photoCount: 64, unknownClusterCount: 3, processingStartedAt: '2026-09-08T14:00:00Z', processingCompletedAt: '2026-09-08T14:04:10Z', processingDurationMs: 250_000 })
  Object.assign(shoots[1]!, { processingCompletedAt: '2026-09-10T10:06:40Z', processingDurationMs: 400_000 })
  media.push(...Array.from({ length: MEDIA_COUNT }, (_, i) => { const id = FIRST_MEDIA + i; const [width, height] = sizeOf(id); return { ...media[3]!, id, shootId: 2, filename: `IMG_${id}.jpg`, path: `C:/Sample/IMG_${id}.jpg`, normalizedRelativePath: `IMG_${id}.jpg`, width, height, thumbnailPath: 'sample', faceCount: facesIn(id).length, personCount: facesIn(id).length, qualityScore: 0.6 + (id % 37) / 100, rating: id % 9 === 0 ? 4 : 0, pickState: id % 11 === 0 ? 'pick' as const : 'none' as const } }))
  for (const item of media.filter(m => m.id < FIRST_MEDIA)) media.splice(media.indexOf(item), 1)
  for (const [shootId, first] of [[1, 2001], [3, 2101], [4, 2201], [5, 2301]] as const) media.push(...Array.from({ length: 12 }, (_, i) => ({ ...media[0]!, id: first + i, shootId, filename: `IMG_${first + i}.jpg`, path: `C:/Sample/IMG_${first + i}.jpg`, normalizedRelativePath: `IMG_${first + i}.jpg`, rating: 0, pickState: 'none' as const })))
  people.splice(0, people.length, ...samplePeople.filter(p => p.name).map(p => ({ ...people[0]!, id: p.id, name: p.name!, team: p.team, faceSampleCount: 3, mediaCount: 0, shootCount: 1 })))
}
function richAnswer(command: string, a: Record<string, unknown>): unknown {
  const named = () => people.map(p => { const mine = richFaces.filter(f => f.personId === p.id); return { ...p, shootCount: new Set(mine.map(f => f.shootId)).size, mediaCount: distinct(mine.filter(f => !a.shootId || f.shootId === a.shootId)) } }).sort((x, y) => y.mediaCount - x.mediaCount)
  const groupsOf = () => [...new Set(richFaces.filter(f => f.shootId === 2 && f.assignment !== 'ignored').map(f => f.clusterId))].map(id => {
    const mine = richFaces.filter(f => f.shootId === 2 && f.clusterId === id), first = mine[0]!, person = people.find(p => p.id === first.personId)
    return { ...clusters[0]!, id, label: first.clusterLabel, personId: first.personId, status: person ? 'named' : 'unnamed', faceCount: mine.length, mediaCount: distinct(mine), personName: person?.name ?? null, coverMediaId: first.mediaId }
  }).sort((x, y) => y.faceCount - x.faceCount)
  const settle = (faces: typeof richFaces, name: string) => {
    let person = people.find(p => p.name.toLowerCase() === name.toLowerCase())
    if (!person) { person = { ...people[0]!, id: Math.max(...people.map(p => p.id)) + 20, name, team: null }; people.push(person) }
    faces.forEach(f => { f.personId = person!.id; f.assignment = 'confirmed' })
    return person
  }
  switch (command) {
    // Started here, a folder works through its files in a couple of seconds and says it has finished.
    case 'start_processing': {
      const target = shoots.find(s => s.id === a.shootId)
      if (!target || target.status !== 'scanned') throw new Error('this folder is not waiting to start')
      Object.assign(target, { status: 'processing', pendingJobs: 1, processingStartedAt: new Date().toISOString() })
      setTimeout(() => { Object.assign(target, { status: 'completed', pendingJobs: 0, processingCompletedAt: new Date().toISOString(), processingDurationMs: 2500, unknownClusterCount: 2 }); void emit('skwad://shoot-changed', { shootId: target.id, reason: 'completed' }) }, 2500)
      return target.photoCount
    }
    case 'list_people': case 'list_enrolled_people': return named()
    case 'list_clusters': return Number(a.shootId) === 2 ? groupsOf().filter(c => a.includeNamed || c.status === 'unnamed') : []
    case 'media_faces': return richFaces.filter(f => f.mediaId === a.mediaId)
    case 'list_faces': {
      const q = a.query as { clusterId?: number; personId?: number; shootId?: number; assignment?: string; limit?: number }
      return richFaces.filter(f => (!q.clusterId || f.clusterId === q.clusterId) && (!q.personId || f.personId === q.personId) && (!q.shootId || f.shootId === q.shootId) && (!q.assignment || f.assignment === q.assignment)).slice(0, q.limit ?? 300).map(f => ({ ...f, personName: people.find(p => p.id === f.personId)?.name ?? null }))
    }
    case 'list_media': {
      const q = a.query as MediaQuery
      if (!q.personId) return undefined
      const ids = new Set(richFaces.filter(f => f.personId === q.personId).map(f => f.mediaId))
      return media.filter(m => ids.has(m.id) && (!q.shootId || m.shootId === q.shootId) && (!q.mediaType || m.mediaType === q.mediaType)).slice(q.offset ?? 0, (q.offset ?? 0) + (q.limit ?? 120))
    }
    case 'name_cluster': return settle(richFaces.filter(f => f.clusterId === a.clusterId), String(a.name))
    case 'name_face': { const face = richFaces.find(f => f.id === a.faceId)!; const person = settle(richFaces.filter(f => f.clusterId === face.clusterId), String(a.name)); return { person, filesAdded: 3, matchesFound: 0 } }
    case 'ignore_cluster': richFaces.filter(f => f.clusterId === a.clusterId).forEach(f => { f.assignment = 'ignored' }); return null
    case 'confirm_faces': { const chosen = richFaces.filter(f => (a.faceIds as number[]).includes(f.id)); chosen.forEach(f => { f.assignment = 'confirmed' }); return chosen.length }
    case 'ignore_faces': richFaces.filter(f => (a.faceIds as number[]).includes(f.id)).forEach(f => { f.assignment = 'ignored' }); return (a.faceIds as number[]).length
    case 'merge_people': { const moved = richFaces.filter(f => f.personId === a.sourceId); moved.forEach(f => { f.personId = Number(a.targetId) }); const kept = people.find(p => p.id === a.targetId), gone = people.find(p => p.id === a.sourceId); if (kept && gone) { const differs = kept.team && gone.team && kept.team !== gone.team; kept.notes = [kept.notes, gone.notes, differs && `Other team: ${gone.team}`].filter(Boolean).join('\n') || null; kept.team ??= gone.team } people.splice(people.findIndex(p => p.id === a.sourceId), 1); return moved.length }
    case 'delete_person': people.splice(people.findIndex(p => p.id === a.personId), 1); richFaces.filter(f => f.personId === a.personId).forEach(f => { f.personId = null; f.assignment = 'unknown' }); return null
    case 'get_progress': return Number(a.shootId) === 1 ? { shootId: 1, mediaTotal: 330, mediaScanned: 330, mediaAnalysed: 214, mediaFailed: 0, facesDetected: 861, facesRecognised: 540, facesUnknown: 321, photosTotal: 312, videosTotal: 18, jobsQueued: 94, jobsRunning: 2, jobsFailed: 0, jobsDone: 214, percent: 64.8, stage: 'analysing', stages: [], active: [], blockedReason: null, blockedKind: null } : undefined
  }
  return undefined
}
mockIPC((command, args) => {
  const a = (args ?? {}) as Record<string, unknown>
  if (flags.has('rich')) {
    const answer = richAnswer(command, a)
    if (answer !== undefined) return answer
  }
  switch (command) {
    case 'startup_status': return { kind: 'ready' }
    case 'get_settings': return { cardCopy1Root: '\\\\nas\\footage\\ingest', cardCopy2Root: 'E:\\Card copies', cardStorageApproved: true }
    case 'card_import_status': return cardStatus(cardPreview ?? 'idle')
    case 'card_import_start': return cardStatus('copying')
    case 'card_import_resume': return cardStatus('copying')
    case 'card_import_clear': case 'card_import_cancel': return null
    // Making the shoot waits, so the "adding it to the library" screen can be seen.
    case 'create_shoot': return new Promise(() => {})
    case 'catalogue_session_status': return { authenticatedOnce: signedIn, isAdmin: flags.has('admin'), passwordChangeRequired: false, accountId: 'workspace-preview', email: profile.email, deviceKeyId: null }
    case 'update_user_profile': {
      const update = a.update as Partial<typeof profile>
      if (update.displayName === 'Refused') throw new Error('The server refused this name.')
      return { ...Object.assign(profile, update) }
    }
    case 'sign_in_skwad': signedIn = true; return { authenticatedOnce: true, passwordChangeRequired: false }
    case 'sign_out_skwad': signedIn = false; return null
    case 'list_local_users': return []
    case 'get_user_profile': return { ...profile }
    case 'list_projects': return previewProjects
    case 'save_project': {
      const incoming = a.project as Project
      const existing = previewProjects.find(project => project.id === incoming.id)
      const saved = { ...incoming, ownerAccountId: existing?.ownerAccountId ?? profile.userId, ownerEmail: existing?.ownerEmail ?? profile.email, accessRole: existing?.accessRole ?? 'owner', updatedAt: new Date().toISOString() }
      previewProjects = [...previewProjects.filter(project => project.id !== saved.id), saved]
      persistProjects(); return saved
    }
    case 'delete_project': previewProjects = previewProjects.filter(project => project.id !== a.projectId); persistProjects(); return null
    case 'replace_project_members': {
      const target = previewProjects.find(project => project.id === a.projectId)
      if (!target) throw new Error('Project not found')
      const saved = { ...target, members: a.members as Project['members'], visibility: (a.members as Project['members']).length > 0 && target.visibility === 'private' ? 'invited' as const : target.visibility, updatedAt: new Date().toISOString() }
      previewProjects = previewProjects.map(project => project.id === saved.id ? saved : project)
      persistProjects(); return saved
    }
    case 'app_info': return { version: 'Sample', paths: {} as AppInfo['paths'], mediaUrlBase: '/sample-media', ffmpegAvailable: true, ffmpegVersion: null, gstreamerAvailable: false, gstreamerVersion: null, videoTrackingBackend: 'none', models: { modelsDirectory: '', available: [], detector: null, embedder: null, detectorHash: null, embedderHash: null, ready: true, message: '' }, accelerators: [], cpuCores: 8, supportedExtensions: [], cacheBytes: 0 } satisfies AppInfo
    case 'list_shoots': return shoots.map(shoot => ({ ...shoot }))
    case 'get_shoot': return shoots.find(s => s.id === a.shootId) ?? null
    case 'rename_shoot': { const target = shoots.find(s => s.id === a.shootId); if (target) target.name = String(a.name); return null }
    case 'start_processing': { const target = shoots.find(s => s.id === a.shootId); if (!target || target.status !== 'scanned') throw new Error('this folder is not waiting to start'); target.status = 'processing'; target.pendingJobs = 1; return target.photoCount }
    case 'reanalyse_shoot': { const target = shoots.find(s => s.id === a.shootId); if (target) target.status = 'processing'; return target ? target.photoCount + target.videoCount : 0 }
    case 'delete_shoot_index': { const index = shoots.findIndex(s => s.id === a.shootId); if (index >= 0) shoots.splice(index, 1); return null }
    case 'open_path': return null
    case 'list_groups': return groups.filter(g => g.shootId === a.shootId).map(summary)
    case 'list_media': {
      const q = a.query as MediaQuery
      return media.filter(m => (!q.shootId || m.shootId === q.shootId) && (!q.groupId || links.get(q.groupId)?.has(m.id)) && (!q.mediaType || m.mediaType === q.mediaType) && (!q.search || m.filename.includes(q.search)) && (!q.minRating || m.rating >= q.minRating) && (!q.personId || taggedMedia.get(q.personId)?.has(m.id))).slice(q.offset ?? 0, (q.offset ?? 0) + (q.limit ?? 120))
    }
    case 'get_media': return media.find(m => m.id === a.mediaId) ?? null
    case 'create_group': {
      const existing = groups.find(g => g.shootId === a.shootId && g.name.toLowerCase() === String(a.name).toLowerCase())
      if (existing) return summary(existing)
      const result = group(Math.max(0, ...groups.map(g => g.id)) + 1, Number(a.shootId), String(a.name)); groups.push(result); links.set(result.id, new Set()); persistLibrary(); return result
    }
    case 'add_media_to_group': { const ids = links.get(Number(a.groupId))!; const before = ids.size; (a.mediaIds as number[]).forEach(id => ids.add(id)); persistLibrary(); return ids.size - before }
    case 'set_media_editorial': media.filter(m => (a.mediaIds as number[]).includes(m.id)).forEach(m => { if (a.rating != null) m.rating = Number(a.rating); if (a.pickState != null) m.pickState = a.pickState as Media['pickState'] }); return (a.mediaIds as number[]).length
    case 'list_people': case 'list_enrolled_people': return !a.shootId ? people : people.map(p => { const mine = taggedMedia.get(p.id); return { ...p, mediaCount: mine ? media.filter(m => mine.has(m.id) && m.shootId === a.shootId).length : a.shootId === 2 ? p.mediaCount : 0 } })
    case 'list_clusters': return clusters.filter(c => c.shootId === a.shootId && (a.includeNamed || c.status === 'unnamed'))
    case 'list_faces': {
      const q = a.query as { clusterId?: number; limit?: number }
      const owner = clusters.find(c => c.id === q.clusterId)
      const boxes = [{ x: 0.4, y: 0.3, w: 0.2, h: 0.3 }, { x: 0.02, y: 0.4, w: 0.12, h: 0.2 }]
      return Array.from({ length: Math.min(q.limit ?? 1, owner?.faceCount ?? 1) }, (_, i) => ({ id: i + 1, mediaId: 4, shootId: 2, mediaFilename: `IMG_${100 + i}.jpg`, mediaType: 'photo', frameTime: null, bbox: boxes[i % 2] }))
    }
    case 'name_cluster': {
      const target = clusters.find(c => c.id === a.clusterId); if (!target) throw new Error('that face group no longer exists')
      let person = people.find(p => p.name.toLowerCase() === String(a.name).toLowerCase())
      if (!person) { person = { ...people[0], id: people.length + 1, name: String(a.name), team: null }; people.push(person) }
      Object.assign(target, { personId: person.id, personName: person.name, status: 'named' }); return person
    }
    case 'assign_group_tag': case 'regenerate_albums': return null
    case 'list_roster': return []
    case 'video_sample_frames': return videoFrames
    case 'video_timelines': return flags.has('video') ? [[1, 'Aarav', [0]], [2, 'Meera', [10]], [null, null, [5, 10]]].map(([personId, personName, times]) => ({ mediaId: 5, personId, personName, appearances: (times as number[]).map(timestamp => ({ id: Number(personId ?? 9) * 100 + timestamp, mediaId: 5, personId, faceId: null, timestamp, endTimestamp: timestamp, confidence: 0.9 })) })) : []
    case 'media_faces': return flags.has('video') && a.mediaId === 5 ? [0, 1, 2, 3].map(i => ({ id: 501 + i, mediaId: 5, shootId: 2, clusterId: 501 + i, bbox: { x: 0.3 + i * 0.12, y: 0.3, w: 0.1, h: 0.2 }, frameTime: videoFrames[Math.min(i, 2)], assignment: i % 2 === 0 ? 'confirmed' : 'unknown', personId: i % 2 === 0 ? i / 2 + 1 : null, recognitionConfidence: null })) : flags.has('faces') ? [0.1, 0.45, 0.8].map((x, i) => ({ id: i + 1, mediaId: a.mediaId, shootId: 2, bbox: { x, y: 0.2 + i * 0.3, w: 0.1, h: 0.15 }, frameTime: null, assignment: i === 2 ? 'unknown' : 'confirmed', personId: i === 2 ? null : i + 1, recognitionConfidence: null })) : []
    case 'list_albums': case 'list_exports': case 'list_loaded_catalogues': return []
    case 'group_stats': return { mediaTotal: 3, grouped: 3, ungrouped: 0 }
    case 'group_links': return [...links].flatMap(([groupId, ids]) => [...ids].map(mediaId => ({ groupId, mediaId })))
    case 'get_shoot_storage': return { recordBytes: 0, previewBytes: 0 }
    case 'get_progress': return Number(a.shootId) === 1
      ? { shootId: 1, mediaTotal: 3, mediaScanned: 3, mediaAnalysed: 2, mediaFailed: 0, facesDetected: 4, facesRecognised: 2, facesUnknown: 2, photosTotal: 3, videosTotal: 0, jobsQueued: 1, jobsRunning: 1, jobsFailed: 0, jobsDone: 2, percent: 67, stage: 'analysing', stages: [], active: [], blockedReason: null, blockedKind: null }
      : { shootId: a.shootId, mediaTotal: 3, mediaScanned: 3, mediaAnalysed: 3, mediaFailed: 0, facesDetected: 0, facesRecognised: 0, facesUnknown: 0, photosTotal: 3, videosTotal: 0, jobsQueued: 0, jobsRunning: 0, jobsFailed: 0, jobsDone: 3, percent: 100, stage: 'complete', stages: [], active: [], blockedReason: null, blockedKind: null }
    case 'get_shoot_telemetry': return { shootId: a.shootId, run: null, samples: [], stages: [] }
    case 'preview_collection_export': case 'preview_export': return { fileCount: 3, totalBytes: 3072000, folders: ['Sample collection'] }
    default: throw new Error('This action needs the desktop app. The browser preview uses sample data only.')
  }
}, { shouldMockEvents: true })

// The preview stands in for the desktop window, so it boots the desktop transport the way main.tsx does.
;(globalThis as { isTauri?: boolean }).isTauri = true
await bootTransport()
const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 15000 } } })
if (flags.has('rich')) await restartEventBridge(client)
ReactDOM.createRoot(document.getElementById('root')!).render(<React.StrictMode><QueryClientProvider client={client}><App /></QueryClientProvider></React.StrictMode>)
