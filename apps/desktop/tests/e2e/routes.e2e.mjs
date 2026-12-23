// Every address, each from a cold start.
// The cases are listed in docs/navigation/USER_JOURNEYS.md. Run: npm run test:e2e
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { page } from './setup.mjs'

const ROUTES = {
  '#/loaded': 'BGIS 2026 · Semi-finals', '#/processing': 'BGIS 2026 · Finals', '#/processed': 'Wedding · Ceremony',
  '#/media': 'All media', '#/folder/2': 'Wedding · Ceremony', '#/people/1': 'Aarav', '#/tagged/Stage/Final': 'Final',
  '#/processed/2': 'to name', '#/processed/2/review': 'Review', '#/processed/2/groups': 'Meera', '#/processed/2/grouping': 'Groups → folders',
  '#/processed/2/people': 'Players', '#/processed/2/export': 'Destination', '#/reference': 'Enroll a person', '#/reference/1': 'Reference samples fed',
  '#/settings': 'Settings', '#/settings/catalogues': 'Folder to publish', '#/profile': 'Profile', '#/collections': 'Projects',
}

test('every address opens its own screen from a cold start, with its own title', async () => {
  const titles = new Set()
  for (const [hash, text] of Object.entries(ROUTES)) {
    await page.open(hash)
    await page.until((wanted) => document.querySelector('.pw-main')?.innerText.toLowerCase().includes(wanted.toLowerCase()), text)
    assert.equal(await page.hash(), hash)
    assert.equal(await page.eval(() => document.body.innerText.includes('could not be shown')), false, hash)
    await page.until(() => document.title.includes('· SKWAD') && !document.title.startsWith('Folder') && !document.title.startsWith('Person'))
    titles.add(await page.eval(() => document.title))
  }
  assert.ok(titles.size >= Object.keys(ROUTES).length - 1, `titles tell screens apart: ${[...titles]}`)
})
