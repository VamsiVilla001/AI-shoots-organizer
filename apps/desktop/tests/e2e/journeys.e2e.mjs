// Moving around: T03, T05, T06, T08, T09.
// The cases are listed in docs/navigation/USER_JOURNEYS.md. Run: npm run test:e2e
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { page, TILE, viewerOpen, viewerShut, selected, scrollTop, historyLength } from './setup.mjs'

test('T03 folder, groups, person, photo, its folder, and back through each', async () => {
  await page.open('#/processed')
  await page.click('.pw-card-open'); await page.at('#/processed/2')
  await page.press('2. Groups'); await page.at('#/processed/2/groups')
  await page.click('.person-card-open', null, 0); await page.at('#/people/1?in=2')
  await page.press('Photos'); await page.at('#/people/1?in=2&type=photo')
  await page.click(TILE); await viewerOpen()
  await page.press('More actions'); await page.press('All files in this folder'); await page.at('#/folder/2')
  await viewerShut()
  const trail = ['#/people/1?in=2&type=photo&preview=4', '#/people/1?in=2&type=photo', '#/processed/2/groups', '#/processed/2', '#/processed']
  for (const hash of trail) { await page.eval(() => history.back()); await page.at(hash) }
  for (const hash of trail.slice(0, -1).reverse()) { await page.eval(() => history.forward()); await page.at(hash) }
})

test('T05 typing and filtering replace, moving pushes', async () => {
  await page.open('#/processed')
  await page.press('Search all media'); await page.at('#/media')
  const length = await historyLength()
  await page.click('input[placeholder="Search files…"]')
  for (const letter of 'frame') await page.type(letter)
  await page.at('#/media?q=frame')
  await page.press('Photos'); await page.at('#/media?q=frame&type=photo')
  assert.equal(await historyLength(), length)
  await page.press('Settings'); await page.at('#/settings')
  for (let i = 0; i < 4; i++) {
    await page.eval(() => history.back()); await page.at('#/media?q=frame&type=photo')
    assert.equal(await page.eval(() => document.querySelector('input[placeholder="Search files…"]').value), 'frame')
    await page.eval(() => history.forward()); await page.at('#/settings')
  }
  assert.equal(await historyLength(), length + 1)
})

test('T06 members are turned away from Admin; administrators are not', async () => {
  await page.open('#/admin')
  await page.at('#/loaded'); await page.text('Admin is for administrators.')
  await page.key('k', { ctrl: true }); await page.box('.pw-palette input'); await page.type('admin')
  assert.equal(await page.eval(() => [...document.querySelectorAll('.pw-palette [role=option] span')].some((e) => e.textContent === 'Admin')), false)
  await page.open('#/admin', 'images&admin')
  await page.box('.pw-sidebar button', 'Admin')
  assert.equal(await page.hash(), '#/admin')
})

test('T06 signing in continues to the address that was asked for', async () => {
  await page.open('#/folder/2?type=photo', 'images&signedout')
  await page.click('input[type=email]'); await page.type('someone@example.test')
  await page.click('input[type=password]'); await page.type('a-test-password')
  await page.key('Enter')
  await page.box(TILE)
  assert.equal(await page.hash(), '#/folder/2?type=photo')
})

test('T08 unsaved edits are asked about, kept after a refusal, and drafts wait', async () => {
  await page.open('#/loaded')
  await page.click('.pw-profile'); await page.at('#/profile')
  const name = '.pw-profile-screen form input'
  await page.click(name, null, 0, { clickCount: 3 }); await page.type('Refused')
  await page.press('Settings'); await page.text('You have changes that are not saved.')
  await page.press('Cancel'); await page.until(() => !document.querySelector('dialog[open]'))
  assert.equal(await page.hash(), '#/profile', 'staying keeps the page')
  await page.eval(() => history.back()); await page.text('You have changes that are not saved.'); await page.key('Escape')
  await page.at('#/profile')
  await page.press('Save'); await page.text('The server refused this name.')
  assert.equal(await page.eval((css) => document.querySelector(css).value, name), 'Refused')
  await page.click(name, null, 0, { clickCount: 3 }); await page.type('Someone')
  await page.press('Save'); await page.text('Profile saved.')
  await page.until(() => document.querySelector('.profile-heading strong')?.textContent === 'Someone')
  await page.press('Settings'); await page.at('#/settings')
  assert.equal(await page.eval(() => Boolean(document.querySelector('dialog[open]'))), false, 'nothing to ask once saved')
  await page.open('#/processed/2')
  await page.click('.pw-face-card .name-picker input'); await page.type('Ros')
  await page.press('2. Groups'); await page.at('#/processed/2/groups')
  await page.press('1. Name faces'); await page.at('#/processed/2')
  assert.equal(await page.eval(() => document.querySelector('.pw-face-card .name-picker input').value), 'Ros')
})

test('T09 a long list keeps its page, selection and place', async () => {
  await page.open('#/folder/2?q=long', 'images&many')
  await page.press('Next'); await page.at('#/folder/2?q=long&from=120')
  await page.text('121–240 files')
  await page.click('.tile-check', null, 0)
  await page.eval(() => { document.querySelector('.pw-main').scrollTop = 700 }); await page.settle(150)
  await page.press('Settings'); await page.at('#/settings')
  await page.eval(() => history.back()); await page.at('#/folder/2?q=long&from=120')
  await page.until(() => Math.abs(document.querySelector('.pw-main').scrollTop - 700) < 2)
  assert.equal(await selected(), '1 selected')
  await page.eval(() => { document.querySelector('.pw-main').scrollTop = 0 })
  await page.press('Videos'); await page.until(() => !location.hash.includes('from='))
  assert.equal(await selected(), null, 'a changed filter starts a new selection')
})
