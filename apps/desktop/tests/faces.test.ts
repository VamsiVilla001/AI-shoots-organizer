import { test } from 'node:test'
import assert from 'node:assert/strict'
import { summariseFaces, nameStatus } from '../src/projectWorkspace/faces.ts'

const cluster = (id: number, over: Record<string, unknown> = {}) => ({
  id, shootId: 1, label: `Unknown ${id}`, personId: null, personName: null, status: 'unnamed',
  faceCount: 4, mediaCount: 3, coverFaceId: id, coverMediaId: id, coverBbox: null, createdAt: '', coverThumbnailPath: null, ...over,
})

test('each unknown person is one card, however many photos they are in', () => {
  const summary = summariseFaces([cluster(1, { faceCount: 40, mediaCount: 30 }), cluster(2)] as never)
  assert.equal(summary.unnamed.length, 2)
  assert.equal(summary.unnamed[0].mediaCount, 30)
})

test('clusters named the same person collapse into one person, not duplicates', () => {
  const summary = summariseFaces([
    cluster(1, { status: 'named', personId: 7, personName: 'Glover', faceCount: 10 }),
    cluster(2, { status: 'named', personId: 7, personName: 'Glover', faceCount: 5 }),
    cluster(3, { status: 'named', personId: 8, personName: 'Meera', faceCount: 2 }),
    cluster(4),
  ] as never)
  assert.equal(summary.people.length, 2)
  assert.equal(summary.people.find(p => p.personId === 7)?.faceCount, 15)
  assert.deepEqual(summary.people.find(p => p.personId === 7)?.clusterIds, [1, 2])
  assert.equal(summary.total, 3, 'two people and one unnamed')
  assert.equal(summary.done, 2)
})

test('says how far along the naming is', () => {
  assert.equal(nameStatus(summariseFaces([]) ), 'none')
  assert.equal(nameStatus(summariseFaces([cluster(1)] as never)), 'working')
  assert.equal(nameStatus(summariseFaces([cluster(1, { status: 'named', personId: 1, personName: 'A' })] as never)), 'finished')
})
