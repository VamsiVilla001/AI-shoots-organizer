// Addresses, keyboard and search: T04, T07, T10, T13, T14.
// The cases are listed in docs/navigation/USER_JOURNEYS.md. Run: npm run test:e2e
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { page, TILE, viewerOpen, viewerShut, photoReady, selected } from './setup.mjs'

test('T04 a pasted preview address opens, survives a reload, and closes to its list', async () => {
  await page.open('#/folder/2?type=photo&preview=5')
  await viewerOpen(); await page.reload(); await viewerOpen()
  await page.key('Escape'); await viewerShut()
  await page.at('#/folder/2?type=photo')
  await page.box(TILE)
  await page.reload()
  assert.equal(await page.hash(), '#/folder/2?type=photo')
})

test('T07 addresses that lead nowhere offer a way on', async () => {
  for (const [hash, text] of [['#/nope', 'That page does not exist'], ['#/folder/abc', 'That page does not exist'], ['#/folder/999', 'That folder is no longer here'], ['#/processed/999/groups', 'That folder is no longer here'], ['#/people/999', 'That person is no longer here']]) {
    await page.open(hash); await page.text(text)
    assert.ok(await page.eval(() => document.querySelector('.pw-main .pw-empty button')), hash)
  }
  await page.open('#/folder/2?preview=999'); await page.text('This file is no longer in the library')
  await page.key('Escape'); await viewerShut(); await page.at('#/folder/2')
  await page.open('#/reference/999'); await page.at('#/reference')
})

test('T10 the whole journey works from the keyboard', async () => {
  await page.open('#/folder/2')
  await page.box(TILE)
  await page.eval(() => document.querySelector('.media-tile').focus())
  await page.key(' '); assert.equal(await selected(), '1 selected')
  await page.key('Enter'); await viewerOpen(); await photoReady()
  for (let i = 0; i < 25; i++) {
    await page.key('Tab')
    assert.equal(await page.eval(() => document.activeElement === document.body || Boolean(document.activeElement.closest('.viewer-backdrop, .notices'))), true, 'Tab stays in the preview')
  }
  await page.key('Escape'); await viewerShut()
  assert.equal(await page.eval(() => document.activeElement === document.querySelector('.media-tile')), true)
  // The right-click menu: arrows move, Escape closes only the menu.
  await page.click(TILE); await viewerOpen(); await photoReady()
  const frame = await page.box('.viewer-stage .frame')
  await page.clickAt(frame.x, frame.y, { button: 'right', buttons: 2 })
  await page.box('.pw-context-menu')
  await page.key('ArrowDown')
  assert.equal(await page.eval(() => document.activeElement.closest('.pw-context-menu') !== null), true)
  await page.key('Escape')
  await page.until(() => !document.querySelector('.pw-context-menu'))
  await viewerOpen()
})

test('T13 rating keys still work on a file, in the list and in the preview', async () => {
  await page.open('#/folder/2')
  await page.box(TILE)
  await page.eval(() => document.querySelector('.media-tile').focus())
  await page.key('3'); await page.until(() => document.querySelectorAll('.media-tile:first-child .star-rating .on').length === 3)
  await page.key('Enter'); await viewerOpen(); await photoReady()
  await page.key('p'); await page.until(() => document.querySelector('.viewer-top').innerText.toLowerCase().includes('pick'))
  await page.key('Escape'); await viewerShut()
  await page.until(() => document.querySelector('.editorial-badges .pick'))
})

test('T14 search finds pages, folders and people, and remembers recent ones', async () => {
  await page.open('#/processed')
  await page.box('.pw-card-open')
  await page.key('k', { ctrl: true }); await page.box('.pw-palette input'); await page.type('meera')
  await page.box('[role=option]', 'Meera'); await page.key('Enter'); await page.at('#/people/2')
  await page.key('k', { ctrl: true })
  await page.until(() => document.querySelector('.pw-palette [role=option] > span:not(.person-face)')?.textContent === 'Meera')
  await page.shot('palette')
  await page.type('frame-7'); await page.press('Search files for “frame-7”'); await page.at('#/media?q=frame-7')
  await page.until(() => document.querySelectorAll('.media-tile').length === 1)
  await page.key('k', { ctrl: true }); await page.key('Escape')
  await page.until(() => !document.querySelector('.pw-palette'))
})
