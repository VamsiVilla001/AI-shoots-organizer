// Direct manipulation on a busy event: naming, merging, sweeping, rating.
// Run: npm run test:e2e
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { page, photoReady, viewerOpen, viewerShut } from './setup.mjs'

const RICH = 'images&rich'
const move = (x, y) => page.mouse('mouseMoved', x, y, { button: 'none', buttons: 0 })
const left = () => page.eval(() => document.querySelector('.pw-naming-left')?.textContent)

test('naming: Enter saves, the card folds away and the next one has the keyboard', async () => {
  await page.open('#/processed/2', RICH)
  await page.box('.pw-face-card')
  assert.equal(await left(), '6 people to name')
  const second = await page.eval(() => document.querySelectorAll('[data-cluster]')[1].dataset.cluster)
  await page.click('.name-picker input'); await page.type('Rohan'); await page.key('Enter')
  await page.until(() => document.querySelector('.pw-naming-left')?.textContent === '5 people to name')
  assert.equal(await page.eval(() => document.activeElement.closest('[data-cluster]')?.dataset.cluster), second)
  await page.until(() => [...document.querySelectorAll('.pw-named-face strong')].some((e) => e.textContent === 'Rohan'))
  // Straight on without the mouse, this time picking someone already named by their face.
  await page.type('me'); await page.key('ArrowDown')
  await page.until(() => document.querySelector('.name-options [aria-selected="true"] strong')?.textContent === 'Meera' && document.querySelector('.name-options .person-face img'))
  await page.key('Enter')
  await page.until(() => document.querySelector('.pw-naming-left')?.textContent === '4 people to name')
  assert.equal(await page.eval(() => document.querySelectorAll('.pw-named-face').length), 9, 'an existing name gains photos, not a second entry')
})

test('naming one by one, skipping, and setting someone aside', async () => {
  await page.open('#/processed/2', RICH)
  await page.press('One by one')
  await page.until(() => document.activeElement.closest('.pw-face-card.big'))
  const first = await page.eval(() => document.querySelector('[data-cluster]').dataset.cluster)
  await page.key('ArrowRight', { ctrl: true })
  await page.until((was) => document.querySelector('[data-cluster]').dataset.cluster !== was, first)
  await page.press('Not someone to name'); await page.text('Set these faces aside?')
  await page.press('Not a person to name')
  await page.until(() => document.querySelector('.pw-naming-left')?.textContent === '5 people to name')
  await page.press('All')
})

test('in a photo: a person and their box light up together, and N goes from face to face', async () => {
  await page.open('#/folder/2', RICH)
  await page.click('.media-tile', null, 24); await viewerOpen(); await photoReady()
  await page.until(() => document.querySelectorAll('.viewer-people li').length === 3 && document.querySelector('.face-tagger'))
  await page.settle(300) // The picture has finished growing.
  const row = await page.box('.viewer-people li', null, 2)
  await move(row.x, row.y)
  await page.until(() => [...document.querySelectorAll('.face-box')].findIndex((b) => b.classList.contains('hot')) >= 0 && document.querySelector('.frame.has-hot'))
  const face = await page.box('.face-box', null, 3)
  await move(face.x, face.y)
  await page.until(() => [...document.querySelectorAll('.viewer-people li')].findIndex((b) => b.classList.contains('hot')) === 2)
  const unnamed = () => page.eval(() => document.querySelectorAll('.face-box.unnamed').length)
  assert.equal(await unnamed(), 3)
  // The first of them is asked about already; N puts the keyboard there.
  await page.text('2 more in this photo after this')
  assert.equal(await page.eval(() => Boolean(document.activeElement.closest('.face-tagger'))), false)
  await page.key('n'); await page.until(() => document.activeElement.closest('.face-tagger'))
  await page.type('Dev'); await page.key('Enter')
  await page.until(() => document.querySelectorAll('.face-box.unnamed').length === 2)
  await page.until(() => document.activeElement?.closest('.face-tagger') && document.activeElement.value === '')
  await page.key('Escape'); await page.until(() => !document.activeElement.closest('.face-tagger'))
  await viewerOpen()
  await page.key('Escape'); await viewerShut()
})

test('in a photo: the strip jumps, stars rate, the panel can be put away', async () => {
  await page.open('#/folder/2', RICH)
  await page.click('.media-tile', null, 3); await viewerOpen(); await photoReady()
  await page.click('.filmstrip button', 'File 6')
  await page.until(() => document.querySelector('.viewer-count')?.textContent.startsWith('6 of'))
  await photoReady()
  await page.click('.viewer-side .star-rating button', '4 stars')
  await page.until(() => document.querySelector('.viewer-stars')?.textContent === '★★★★')
  const wide = await page.eval(() => document.querySelector('.viewer-stage').clientWidth)
  await page.key('i'); await page.until(() => !document.querySelector('.viewer-side'))
  assert.ok((await page.eval(() => document.querySelector('.viewer-stage').clientWidth)) > wide + 200, 'the photo takes the room')
  await page.key('i'); await page.until(() => document.querySelector('.viewer-side'))
  await page.key('Escape'); await viewerShut()
  await page.until(() => document.querySelectorAll('.media-tile')[5].querySelectorAll('.star-rating .on').length === 4)
})

test('stars on a tile rate it without opening it; the same star clears', async () => {
  await page.open('#/folder/2', RICH)
  const tile = await page.box('.media-tile', null, 1)
  await move(tile.x, tile.y)
  const on = () => page.eval(() => document.querySelectorAll('.media-tile')[1].querySelectorAll('.star-rating .on').length)
  // The first tile's stars are not shown, so the third star here is this tile's.
  const star = () => page.eval(() => { const r = document.querySelectorAll('.media-tile')[1].querySelectorAll('.star-rating button')[2].getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2] })
  await page.clickAt(...await star()); await move(5, 5)
  await page.until(() => document.querySelectorAll('.media-tile')[1].querySelectorAll('.star-rating .on').length === 3)
  assert.equal(await page.eval(() => Boolean(document.querySelector('.viewer-backdrop'))), false)
  await move(tile.x, tile.y); await page.clickAt(...await star()); await move(5, 5)
  await page.until(() => document.querySelectorAll('.media-tile')[1].querySelectorAll('.star-rating .on').length === 0)
  assert.equal(await on(), 0)
})

test('tile size is remembered', async () => {
  await page.open('#/folder/2', RICH)
  await page.box('.media-tile')
  const width = () => page.eval(() => document.querySelector('.media-tile').getBoundingClientRect().width)
  const before = await width()
  await page.eval(() => document.querySelector('.tile-size input').focus())
  for (let i = 0; i < 5; i++) await page.key('ArrowRight')
  await page.until((was) => document.querySelector('.media-tile').getBoundingClientRect().width > was + 40, before)
  const after = await width()
  await page.reload(); await page.box('.media-tile')
  assert.equal(await width(), after)
  await page.eval(() => localStorage.removeItem('skwad.tile.media'))
})

test('sweeping a card flips through that person’s photos and nothing opens', async () => {
  await page.open('#/processed/2/groups', RICH)
  const card = await page.box('.person-card .scrub', null, 0)
  const seen = new Set()
  for (let i = 0; i <= 12; i++) {
    await move(card.x - card.width / 2 + 3 + (i * (card.width - 6)) / 12, card.y); await page.settle(60)
    seen.add(await page.eval(() => document.querySelector('.scrub-photo')?.src ?? ''))
  }
  assert.ok(seen.size >= 8, `${seen.size} different photos went by`)
  await move(5, 5); await page.until(() => !document.querySelector('.scrub-photo'))
  assert.equal(await page.hash(), '#/processed/2/groups')
})

test('Groups are kept apart by folder: this one open at the top, the others under their names', async () => {
  await page.open('#/processed/2/groups', RICH)
  await page.box('.person-card')
  const folders = () => page.eval(() => [...document.querySelectorAll('.people-folder')].map((f) => ({
    name: f.querySelector('.people-folder-head strong').textContent, about: f.querySelector('.people-folder-head span').textContent,
    open: f.querySelector('.people-folder-head').getAttribute('aria-expanded'), cards: [...f.querySelectorAll('.person-card')].map((c) => `${c.querySelector('strong').textContent}: ${c.querySelector('.person-card-count').textContent}`),
  })))
  await page.until(() => document.querySelectorAll('.people-folder-head span')[2]?.textContent === 'nobody named yet')
  const [day, rehearsal, press] = await folders()
  assert.deepEqual([day.name, day.about, day.open, day.cards.length], ['BGIS 2026 · Day 1', '8 people', 'true', 8])
  assert.deepEqual([rehearsal.name, rehearsal.about, rehearsal.open, rehearsal.cards.length], ['BGIS 2026 · Rehearsal', '5 people', 'false', 0])
  assert.deepEqual([press.name, press.open], ['Press day', 'false'])
  // The same person has the count of each folder on its card.
  await page.press('BGIS 2026 · Rehearsal')
  await page.until(() => document.querySelectorAll('.people-folder')[1].querySelectorAll('.person-card').length === 5)
  const card = (folder) => folder.cards.find((c) => c.startsWith('Meera'))
  const [here, there] = await folders()
  assert.notEqual(card(here), card(there))
  const files = Number(/(\d+) files?$/.exec(card(there))[1])
  // Opening one shows the files of that folder, and all of them a click away.
  await page.eval(() => [...document.querySelectorAll('.people-folder')[1].querySelectorAll('.person-card')].find((c) => c.querySelector('strong').textContent === 'Meera').querySelector('.person-card-open').click())
  await page.at('#/people/2?in=4')
  await page.until((n) => document.querySelectorAll('.media-tile').length === n, files)
  await page.press('All folders'); await page.at('#/people/2?in=4&show=all')
  await page.until((n) => document.querySelectorAll('.media-tile').length > n, files)
  // Back finds the second folder still open.
  await page.eval(() => history.back()); await page.at('#/processed/2/groups')
  await page.until(() => document.querySelectorAll('.people-folder')[1]?.querySelectorAll('.person-card').length === 5)
})

test('searching looks in every folder, and an export takes people from one folder', async () => {
  await page.open('#/processed/2/groups', RICH)
  await page.box('.person-card')
  await page.click('.pw-search input'); await page.type('aarav')
  await page.until(() => document.querySelectorAll('.person-card').length === 2 && document.querySelectorAll('.people-folder').length === 2)
  await page.click('.person-card input', null, 0); await page.click('.person-card input', null, 1)
  const exporting = () => page.eval(() => [...document.querySelectorAll('.pw-selection button')].find((b) => b.textContent === 'Export selected').disabled)
  assert.equal(await exporting(), true); await page.text('Export one folder at a time')
  await page.click('.person-card input', null, 0)
  assert.equal(await exporting(), false)
  await page.press('Export selected'); await page.at('#/processed/4/export?people=1')
})

test('dragging one person onto another asks which name to keep, then merges', async () => {
  await page.open('#/processed/2/groups', RICH)
  await page.box('.person-card')
  const names = () => page.eval(() => [...document.querySelectorAll('.person-card strong')].map((e) => e.textContent))
  // Two people in different teams.
  const [first, source, target, ...others] = await names()
  await page.drag('.person-card', 1, 2)
  await page.text('Are these the same person?')
  // The other team is not lost, and the dialog says where it goes.
  await page.text('The team stays'); await page.text('is added to the notes')
  await page.press(`Merge into ${target}`)
  await page.until((gone) => ![...document.querySelectorAll('.person-card strong')].some((e) => e.textContent === gone), source)
  assert.equal((await names()).length, others.length + 2, `${first} and the rest are untouched`)
})

test('a deletion is asked about in the app, and Enter alone never confirms it', async () => {
  await page.open('#/processed/2/groups', RICH)
  await page.box('.person-card')
  await page.settle(350) // The cards have settled.
  const count = () => page.eval(() => document.querySelectorAll('.person-card').length)
  const before = await count()
  await page.click('.person-card input', null, 0)
  await page.press('Delete selected'); await page.text('Delete 1 person?')
  await page.key('Enter'); await page.until(() => !document.querySelector('dialog[open]'))
  assert.equal(await count(), before)
  await page.press('Delete selected'); await page.press('Delete')
  await page.until((was) => document.querySelectorAll('.person-card').length === was - 1, before)
  assert.deepEqual(page.dialogs, [], 'no browser pop-up')
})

test('? lists the shortcuts, but not while typing', async () => {
  await page.open('#/processed/2/groups', RICH)
  await page.click('.pw-search input'); await page.key('?')
  assert.equal(await page.eval(() => Boolean(document.querySelector('dialog[open]'))), false)
  await page.eval(() => document.activeElement.blur()); await page.key('?')
  await page.text('Name the next face'); await page.key('Escape')
  await page.until(() => !document.querySelector('dialog[open]'))
})

test('a started folder stays on Loaded as done, then on Processing as finished, and says when it is ready', async () => {
  await page.open('#/loaded', RICH)
  await page.box('.pw-cover-card')
  const record = (name) => page.until((wanted) => [...document.querySelectorAll('.stage-record')].map((r) => r.innerText.replace(/\s+/g, ' ')).find((t) => t.includes(wanted)), name)
  await page.press('Start processing')
  await page.until(() => !document.querySelector('.pw-cover-card'))
  await page.text('Everything you loaded has been started.')
  assert.match(await record('Sponsor shoot'), /12 files loaded.*Loaded Processing/)
  await page.press('2. Processing'); await page.at('#/processing')
  assert.equal(await page.eval(() => document.querySelectorAll('.pw-job').length), 2)
  await page.until(() => document.querySelectorAll('.pw-job').length === 1)
  assert.match(await record('Sponsor shoot'), /finished .* took 3 s Processed 2 to name/)
  await page.text('has finished processing. 2 people to name.')
  await page.click('.stage-record', null, 0); await page.at('#/processed/3')
})

test('controls stay where they are once they are on screen', async () => {
  for (const hash of ['#/people/1', '#/folder/2', '#/processed/2/groups', '#/media']) {
    await page.open('#/profile', RICH)
    await page.eval((next) => {
      window.places = new Set()
      const watch = () => {
        const at = [...document.querySelectorAll('.pw-toolbar .pw-segment button')].filter((e) => e.offsetParent).map((e) => { const r = e.getBoundingClientRect(); return `${Math.round(r.left)},${Math.round(r.top)}` })
        if (at.length) window.places.add(at.join(' '))
        requestAnimationFrame(watch)
      }
      watch(); location.hash = next
    }, hash)
    await page.box('.pw-toolbar .pw-segment button'); await page.settle(700)
    assert.deepEqual((await page.eval(() => [...window.places])).length, 1, `${hash}: ${(await page.eval(() => [...window.places])).join(' then ')}`)
  }
})

test('a screen full of faces that are already loaded draws every time', async () => {
  for (let i = 0; i < 12; i++) {
    await page.open('#/processed/2', RICH)
    await page.press('One by one')
    await page.until(() => document.querySelectorAll('.pw-face-card.big .crop img').length > 5 && document.querySelector('.pw-one-steps'))
    await page.eval(() => localStorage.removeItem('skwad.naming'))
  }
})

test('a match the second opinion doubts is marked, counted and left out of Confirm All', async () => {
  const cards = () => page.eval(() => [...document.querySelectorAll('.face-card')].map((card) => card.querySelector('.opinion')?.textContent ?? ''))
  await page.open('#/processed/2', 'images&rich&opinion')
  await page.press('Review automatic matches · 2 to check')
  await page.until(() => document.querySelectorAll('.face-card').length === 4)
  // Doubted ones first; the one the model agreed with carries no mark.
  assert.deepEqual((await cards()).slice(0, 2), ['Check this one', 'Check this one'])
  assert.deepEqual((await cards()).slice(2).sort(), ['', 'Not checked'])
  await page.text('Second opinion: 2 to check, 1 not checked. Confirm All leaves those for you.')
  await page.press('Confirm All (2)')
  await page.until(() => document.querySelectorAll('.face-card').length === 2)
  assert.deepEqual(await cards(), ['Check this one', 'Check this one'])
  assert.equal(await page.eval(() => [...document.querySelectorAll('button')].some((b) => b.textContent.startsWith('Confirm All'))), false)
})
