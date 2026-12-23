// Looking at photos: T01, T02, T12.
// The cases are listed in docs/navigation/USER_JOURNEYS.md. Run: npm run test:e2e
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { page, TILE, viewerOpen, viewerShut, photoReady, count, selected, scrollTop, historyLength } from './setup.mjs'

test('T01 preview from a scrolled, filtered list with two files selected', async () => {
  await page.open('#/folder/2?sort=filename&q=long', 'images&many')
  await page.box(TILE)
  await page.until(() => document.querySelectorAll('.media-tile').length === 120)
  await page.eval(() => { document.querySelector('.pw-main').scrollTop = 900 })
  await page.settle(150)
  // Two tiles that are fully on screen, then a third to look at.
  const first = await page.eval(() => [...document.querySelectorAll('.media-tile')].findIndex((t) => t.getBoundingClientRect().top > 60))
  const top = () => page.eval((i) => document.querySelectorAll('.media-tile')[i].getBoundingClientRect().top, first)
  const place = await top()
  await page.click('.tile-check', null, first)
  await page.click('.tile-check', null, first + 1)
  assert.equal(await selected(), '2 selected')
  await page.settle(150)
  const before = { hash: await page.hash(), scroll: await scrollTop(), length: await historyLength() }
  assert.ok(Math.abs((await top()) - place) < 2, 'selecting did not move the photos')
  await page.click(TILE, null, first + 2)
  await viewerOpen(); await photoReady()
  assert.equal(await count(), `${first + 3} of 120 shown`)
  await page.press('Zoom in')
  await page.until(() => document.querySelector('.viewer-stage.zoomed'))
  await page.shot('viewer-zoomed')
  await page.key('ArrowRight')
  await page.until((wanted) => document.querySelector('.viewer-count')?.textContent === wanted, `${first + 4} of 120 shown`)
  await photoReady()
  await page.press('Close (Esc)')
  await viewerShut()
  await page.settle(200)
  assert.equal(await page.hash(), before.hash)
  assert.equal(await selected(), '2 selected')
  assert.ok(Math.abs((await scrollTop()) - before.scroll) < 2, 'same scroll position')
  assert.equal(await page.eval(() => [...document.querySelectorAll('.media-tile')].indexOf(document.activeElement)), first + 2, 'focus is back on the thumbnail')
  assert.equal(await historyLength(), before.length + 1, 'one entry, now a Forward')
})

test('T01 zoom is bounded, pans, and a drag is not a click', async () => {
  await page.open('#/folder/2?preview=4')
  await viewerOpen(); await photoReady()
  const frame = () => page.eval(() => { const r = document.querySelector('.viewer-stage .frame').getBoundingClientRect(); const s = document.querySelector('.viewer-stage').getBoundingClientRect(); return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, stageLeft: s.left, stageRight: s.right } })
  const fitted = await frame()
  await page.wheel(720, 450, 400); await page.settle(150)
  assert.equal((await frame()).width, fitted.width, 'never smaller than fitted')
  for (let i = 0; i < 12; i++) await page.wheel(720, 450, -500)
  await page.settle(200)
  const big = await frame()
  assert.ok(big.width / fitted.width <= 8.01 && big.width / fitted.width > 7.9, 'stops at 8 times')
  await page.mouse('mousePressed', 720, 450)
  for (let i = 1; i <= 40; i++) await page.mouse('mouseMoved', 720 + i * 200, 450)
  await page.mouse('mouseReleased', 8720, 450); await page.settle(150)
  const panned = await frame()
  assert.ok(panned.left > big.left, 'moved with the drag')
  assert.ok(panned.left <= panned.stageLeft + 20, 'the picture cannot be dragged off the stage')
  await viewerOpen()
  await page.key('z'); await page.settle(100)
  assert.equal((await frame()).width, fitted.width)
})

test('T01 touch: a tap opens, a pinch zooms, buttons do the same', async () => {
  await page.size(390, 844)
  await page.open('#/folder/2')
  const tile = await page.box(TILE)
  await page.touch('touchStart', [{ x: tile.x, y: tile.y }]); await page.touch('touchEnd', [])
  await viewerOpen(); await photoReady()
  await page.touch('touchStart', [{ x: 150, y: 450, id: 0 }, { x: 240, y: 450, id: 1 }])
  await page.touch('touchMove', [{ x: 60, y: 450, id: 0 }, { x: 330, y: 450, id: 1 }])
  await page.touch('touchEnd', [])
  await page.until(() => document.querySelector('.viewer-stage.zoomed'))
  await page.shot('viewer-phone')
  await page.press('Close (Esc)'); await viewerShut()
  await page.size(1440, 900)
})

test('T02 a photo that fails can be retried, passed over, or left', async () => {
  page.failing.add(5)
  await page.open('#/folder/2')
  await page.click(TILE, null, 1)
  await page.text('This photo could not be loaded')
  await page.shot('viewer-failed')
  await page.press('Next (right arrow)'); await photoReady()
  await page.key('ArrowLeft'); await page.text('This photo could not be loaded')
  page.failing.clear()
  await page.press('Try again'); await photoReady()
  await page.key('Escape'); await viewerShut()
})

test('T02 a slow photo never replaces the one now on screen', async () => {
  page.delays.set(4, 900)
  await page.open('#/folder/2')
  await page.click(TILE, null, 0)
  await page.until(() => document.querySelector('.viewer-placeholder'))
  await page.shot('viewer-loading')
  await page.key('ArrowRight'); await photoReady()
  await page.settle(1100)
  assert.match(await page.eval(() => document.querySelector('.viewer-stage img').src), /full\/5/)
})

test('T12 opening and closing forty times leaves nothing behind', async () => {
  await page.open('#/folder/2')
  await page.box(TILE)
  const cycle = async () => { await page.click(TILE); await viewerOpen(); await page.key('Escape'); await viewerShut() }
  await cycle()
  const length = await historyLength()
  for (let i = 0; i < 40; i++) await cycle()
  assert.equal(await historyLength(), length)
  // Holding the arrow key down lands on the last file, not past it.
  await page.click(TILE); await viewerOpen()
  for (let i = 0; i < 15; i++) await page.key('ArrowRight')
  await page.until(() => document.querySelector('.viewer-count')?.textContent === '3 of 3 shown')
  await page.key('Escape'); await viewerShut(); await page.at('#/folder/2')
})

test('T01 full screen stays on while stepping, and ends with the preview', async () => {
  await page.open('#/folder/2')
  await page.click(TILE); await viewerOpen(); await photoReady()
  await page.press('Full screen')
  await page.until(() => document.fullscreenElement)
  await page.press('Next (right arrow)'); await photoReady()
  assert.equal(await page.eval(() => Boolean(document.fullscreenElement)), true)
  await page.press('Close (Esc)'); await viewerShut()
  await page.until(() => !document.fullscreenElement)
})

test('a camera-card notice waits until its section is on screen', async () => {
  await page.open('#/settings', 'images&card=released')
  await page.settle(600)
  assert.equal(await page.eval(() => Boolean(document.querySelector('dialog[open]'))), false)
  await page.press('Media Processing')
  await page.until(() => document.querySelector('dialog[open]')?.getBoundingClientRect().height > 0)
})

test('face boxes sit on the picture, and all of it is on screen, however tall the top bar', async () => {
  for (const [width, height] of [[1440, 900], [1100, 680], [1920, 1080], [390, 844]]) {
    await page.size(width, height)
    await page.open('#/folder/2?preview=4', 'images&faces')
    await viewerOpen(); await photoReady()
    await page.until(() => document.querySelectorAll('.face-box').length === 3)
    await page.settle(150)
    const off = await page.eval(() => {
      const image = document.querySelector('.viewer-stage .frame img:not(.viewer-placeholder)').getBoundingClientRect()
      const stage = document.querySelector('.viewer-stage').getBoundingClientRect()
      const boxes = [...document.querySelectorAll('.face-box')].map((box, i) => {
        const at = box.getBoundingClientRect()
        return Math.max(Math.abs(at.top - image.top - (0.2 + i * 0.3) * image.height), Math.abs(at.left - image.left - [0.1, 0.45, 0.8][i] * image.width))
      })
      return { box: Math.max(...boxes), below: image.bottom - stage.bottom, beside: image.right - stage.right, shape: Math.abs(image.width / image.height - 16 / 9) }
    })
    assert.ok(off.box < 3, `${width}x${height}: a box is ${off.box.toFixed(0)}px from its place`)
    assert.ok(off.below <= 1 && off.beside <= 1, `${width}x${height}: the photo is cut off by ${Math.max(off.below, off.beside).toFixed(0)}px`)
    assert.ok(off.shape < 0.02, `${width}x${height}: the photo is stretched`)
  }
  await page.shot('viewer-faces')
  await page.size(1440, 900)
})

const at = (file, frame = null) => page.until(([wanted, chip]) => document.querySelector('.viewer-count')?.textContent === wanted
  && (document.querySelector('.video-sample-nav .active')?.textContent ?? null)?.slice(0, 7) === (chip ?? undefined), [`${file} of 3 shown`, frame])

test('every arrow key goes to another image: files, and the frames of a video', async () => {
  await page.open('#/folder/2', 'images&video')
  await page.box(TILE)
  await page.click(TILE, null, 0)
  await viewerOpen(); await at(1)
  // Down goes through the frames of the video, then on to the next file.
  await page.key('ArrowDown'); await at(2, '1. 0:00')
  await page.key('ArrowDown'); await at(2, '2. 0:05')
  await page.key('ArrowDown'); await at(2, '3. 0:10')
  await page.key('ArrowUp'); await at(2, '2. 0:05')
  await page.key('ArrowDown'); await page.key('ArrowDown'); await at(3)
  // Up comes back the same way, and stops at the first file.
  await page.key('ArrowUp'); await at(2, '1. 0:00')
  await page.key('ArrowUp'); await at(1)
  await page.key('ArrowUp'); await page.settle(150); await at(1)
  // Left and right always change file, whichever frame is showing.
  await page.key('ArrowRight'); await at(2, '1. 0:00')
  await page.key('ArrowRight'); await at(3)
  await page.key('ArrowLeft'); await at(2, '1. 0:00')
  await page.key('ArrowLeft'); await at(1)
})

test('left and right leave an empty name box, but never one with a name typed in it', async () => {
  const named = () => page.until(() => document.activeElement?.matches('.face-tagger input'))
  await page.open('#/folder/2', 'images&video')
  await page.box(TILE)
  await page.click(TILE, null, 1)
  await viewerOpen(); await at(2, '1. 0:00')
  await page.key('ArrowDown'); await at(2, '2. 0:05')
  await page.key('n'); await named()
  await page.key('ArrowRight'); await at(3)
  await page.key('ArrowUp'); await at(2, '1. 0:00')
  await page.key('ArrowDown'); await at(2, '2. 0:05')
  await page.key('n'); await named()
  await page.type('Me'); await page.key('ArrowLeft'); await page.key('ArrowRight'); await page.settle(150)
  assert.equal(await page.eval(() => document.activeElement.value), 'Me')
  await at(2, '2. 0:05')
})

test('in a video, somebody recognised looks different from somebody unknown, in the frames and in the list', async () => {
  await page.open('#/folder/2', 'images&video')
  await page.box(TILE); await page.click(TILE, null, 1)
  await viewerOpen(); await at(2, '1. 0:00')
  const row = (selector) => page.eval((css) => [...document.querySelectorAll(css)].map((e) => { const s = getComputedStyle(e); return [e.textContent.trim(), s.borderTopColor, s.borderTopStyle] }), selector)
  await page.box('.face-box')
  const box = (await row('.face-box'))[0][1]
  await page.key('ArrowDown'); await at(2, '2. 0:05')
  await page.settle(400) // The colours fade.
  const frames = await row('.video-sample-nav .chip')
  assert.deepEqual(frames.map(([text]) => text), ['1. 0:00 · 1 named', '2. 0:05 · 1 to name', '3. 0:10 · 1 named · 1 to name'])
  assert.deepEqual([frames[0][1], frames[2][1]], [box, box], 'a frame with somebody recognised has the green of the face box')
  assert.notEqual(frames[1][1], box)
  const list = await row('.timeline-chips .chip')
  assert.deepEqual(list.map(([text]) => text), ['Aarav · 0:00', 'Meera · 0:10', 'Unknown · 0:05', 'Unknown · 0:10'])
  assert.deepEqual(list.map(([, colour, style]) => [colour === box, style]), [[true, 'solid'], [true, 'solid'], [false, 'dashed'], [false, 'dashed']])
})
