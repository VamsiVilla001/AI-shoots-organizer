// Run: node --experimental-strip-types --test apps/desktop/tests/
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { compareVersions, versionGap, versionGapMessage } from '../src/version.ts'

test('orders release numbers and pre-releases the semver way', () => {
  assert.equal(compareVersions('2.0.0', '2.0.0'), 0)
  assert.ok(compareVersions('2.0.1', '2.0.0') > 0)
  assert.ok(compareVersions('2.10.0', '2.9.0') > 0)
  assert.ok(compareVersions('2.0.0-alpha.4', '2.0.0-alpha.3') > 0)
  assert.ok(compareVersions('2.0.0-alpha.10', '2.0.0-alpha.9') > 0)
  assert.ok(compareVersions('2.0.0', '2.0.0-alpha.9') > 0)
  assert.ok(compareVersions('2.0.0-beta.1', '2.0.0-alpha.9') > 0)
})

test('the same version on both sides needs no notice', () => {
  assert.equal(versionGap('2.0.0-alpha.3', '2.0.0-alpha.3'), null)
  assert.equal(versionGap('2.0.0-alpha.3', undefined), null)
})

test('says which side is behind', () => {
  assert.equal(versionGap('2.0.0-alpha.3', '2.0.0-alpha.4')?.kind, 'clientOlder')
  assert.equal(versionGap('2.0.0-alpha.4', '2.0.0-alpha.3')?.kind, 'serverOlder')
  assert.equal(versionGap('2.0.0-alpha.3', 'nightly')?.kind, 'different')
})

test('tells the person what to do, with both versions', () => {
  const older = versionGapMessage(versionGap('2.0.0-alpha.3', '2.0.0-alpha.4')!)
  assert.match(older, /older than the server/)
  assert.match(older, /2\.0\.0-alpha\.3/)
  assert.match(older, /2\.0\.0-alpha\.4/)
  assert.match(versionGapMessage(versionGap('2.0.0-alpha.4', '2.0.0-alpha.3')!), /server is older/)
})
