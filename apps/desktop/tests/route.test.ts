import assert from 'node:assert/strict'
import { test } from 'node:test'
import { contextKey, formatHash, parseHash, type View } from '../src/route.ts'

const views: View[] = [
  { name: 'stage', stage: 'loaded' },
  { name: 'stage', stage: 'processed' },
  { name: 'tag', shootId: 12, step: 'faces' },
  { name: 'tag', shootId: 12, step: 'export' },
  { name: 'folder', shootId: null },
  { name: 'folder', shootId: 3 },
  { name: 'person', personId: 5 },
  { name: 'tagged', tag: 'Stage', value: 'Grand final / day 2?' },
  { name: 'reference', personId: null },
  { name: 'reference', personId: 7 },
  { name: 'settings', tab: 'general' },
  { name: 'settings', tab: 'catalogues' },
  { name: 'admin' },
  { name: 'profile' },
  { name: 'collections' },
]

test('every view survives the trip through an address', () => {
  for (const view of views) assert.deepEqual(parseHash(formatHash(view)).view, view, formatHash(view))
})

test('an empty address is the first page', () => {
  assert.deepEqual(parseHash('').view, { name: 'stage', stage: 'loaded' })
  assert.deepEqual(parseHash('#/').view, { name: 'stage', stage: 'loaded' })
})

test('addresses that point nowhere are not guessed at', () => {
  for (const hash of ['#/nope', '#/folder', '#/folder/abc', '#/folder/0', '#/processed/12/nope', '#/processed/x', '#/settings/x', '#/admin/1', '#/tagged/one']) {
    assert.equal(parseHash(hash).view.name, 'notFound', hash)
  }
})

test('filters travel with the address, and the preview is not part of the place', () => {
  const route = parseHash('#/folder/3?type=video&q=day+1&preview=9')
  assert.equal(route.query.get('type'), 'video')
  assert.equal(route.query.get('q'), 'day 1')
  assert.equal(contextKey('#/folder/3?type=video&preview=9'), '#/folder/3?type=video')
})
