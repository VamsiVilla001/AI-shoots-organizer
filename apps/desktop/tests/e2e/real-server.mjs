// The main journey against a real skwad-server with a throwaway database, library and photos.
// Not part of npm run test:e2e: see docs/navigation/USER_JOURNEYS.md for how to start one.
//   node tests/e2e/real-server.mjs <folder holding run.json, library/ and photos/> [step]
import fs from 'node:fs'
import path from 'node:path'
import { launch } from './browser.mjs'

const [home, stage = 'ingest'] = process.argv.slice(2)
const run = JSON.parse(fs.readFileSync(path.join(home, 'run.json'), 'utf8').replace(/^\uFEFF/, ''))
const secretFile = path.join(home, 'account.json')
const site = `http://127.0.0.1:${run.web}`
const page = await launch(site)
const results = []
const step = async (name, work) => {
  const started = Date.now()
  try {
    const note = await work()
    results.push(`ok   ${name} (${Date.now() - started} ms)${note ? `: ${note}` : ''}`)
  } catch (error) {
    results.push(`FAIL ${name}: ${String(error.message).slice(0, 260)}`)
    await page.shot(`real-fail-${results.length}`)
  }
}
const fill = async (selector, text, nth = 0) => { await page.click(selector, null, nth, { clickCount: 3 }); await page.type(text) }

async function signIn() {
  await page.eval(() => 0)
  await page.navigate(site)
  await page.until(() => document.querySelector('.auth-shell, .pw-main'))
  await page.until(() => !document.querySelector('.auth-loading'))
  // A browser with no server chosen yet asks for one.
  if (await page.eval(() => !document.querySelector('input[type=email]') && !document.querySelector('.pw-main'))) await page.press('Connect')
  await page.until(() => document.querySelector('input[type=email], .pw-main'))
  if (await page.eval(() => Boolean(document.querySelector('.pw-main')))) return
  let account
  if (fs.existsSync(secretFile)) account = JSON.parse(fs.readFileSync(secretFile, 'utf8'))
  else {
    const first = fs.readFileSync(path.join(home, 'library/auth/first-admin-password.txt'), 'utf8')
    account = { email: /^email:\s*(\S+)/m.exec(first)[1], password: /^password:\s*(\S+)/m.exec(first)[1], fresh: true }
  }
  await fill('input[type=email]', account.email)
  await fill('input[type=password]', account.password)
  await page.press('Sign in')
  if (account.fresh) {
    const chosen = `e2e-${Math.random().toString(36).slice(2)}-pass`
    await page.text('Set your private password')
    await fill('input[type=password]', account.password)
    await fill('input[type=password]', chosen, 1)
    await fill('input[type=password]', chosen, 2)
    await page.press('Change password and sign in')
    fs.writeFileSync(secretFile, JSON.stringify({ email: account.email, password: chosen }))
  }
  await page.box('.pw-sidebar')
}

const card = () => page.eval(() => [...document.querySelectorAll('.pw-cover-card, .pw-job')].map((c) => c.innerText.replace(/\s+/g, ' ')).join(' | '))
const loadedImages = (css) => page.eval((selector) => [...document.querySelectorAll(selector)].filter((i) => i.complete && i.naturalWidth > 0).length, css)
const full = () => page.until(() => { const i = document.querySelector('.viewer-stage img:not(.viewer-placeholder):not(.viewer-pending)'); return i && i.naturalWidth > 0 && [i.naturalWidth, i.naturalHeight] })

try {
  await step('sign in through the app', signIn)
  if (stage === 'ingest') {
    await step('add a folder', async () => {
      await page.press('Add media')
      await fill('.pw-dialog input', path.join(home, 'photos', 'Day 1'), 0)
      await fill('.pw-dialog input', 'Day 1', 1)
      await page.key('Enter')
      await page.until(() => !document.querySelector('dialog[open]'))
      await page.text('Day 1')
    })
    await step('it waits under Loaded media, then Start', async () => {
      await page.until(() => [...document.querySelectorAll('button')].some((b) => b.textContent === 'Start processing'))
      const note = await card()
      await page.press('Start processing')
      await page.text('is processing')
      return note
    })
  }
  if (stage === 'browse') {
    await step('the folder is under Processed', async () => {
      await page.navigate(`${site}/#/processed`)
      await page.until(() => document.querySelector('.pw-cover-card .pw-card-open'))
      return card()
    })
    await step('one click opens it; naming page', async () => {
      await page.click('.pw-card-open')
      await page.until(() => /#\/processed\/\d+$/.test(location.hash))
      await page.until(() => !document.querySelector('.pw-loading'))
      return page.eval(() => document.querySelector('.pw-name-faces')?.innerText.replace(/\s+/g, ' ').slice(0, 90))
    })
    await step('all files: real thumbnails', async () => {
      await page.press('See all files')
      await page.until(() => document.querySelectorAll('.media-tile').length >= 120)
      await page.until(() => [...document.querySelectorAll('.media-tile img')].slice(0, 12).every((i) => i.complete && i.naturalWidth > 0))
      return `${await page.eval(() => document.querySelectorAll('.media-tile').length)} tiles, ${await loadedImages('.media-tile img')} pictures loaded (lazy), ${await page.eval(() => document.querySelector('.pw-pagination').innerText.replace(/\s+/g, ' '))}`
    })
    await step('preview loads the full photo', async () => {
      await page.click('.media-tile')
      const size = await full()
      await page.shot('real-viewer')
      return `${size.join('×')}, ${await page.eval(() => document.querySelector('.viewer-count').textContent)}`
    })
    await step('arrows, zoom, and a rotated photo', async () => {
      for (let i = 0; i < 4; i++) await page.key('ArrowRight')
      await page.until(() => document.querySelector('.viewer-top strong').textContent === 'IMG_0005.jpg')
      const size = await full()
      await page.press('Zoom in')
      await page.until(() => document.querySelector('.viewer-stage.zoomed'))
      await page.key('z')
      return `IMG_0005 shows ${size.join('×')}`
    })
    await step('rating saves to the server and survives a reload', async () => {
      await page.key('4')
      await page.until(() => document.querySelector('.viewer-top').innerText.includes('★★★★'))
      await page.reload()
      await page.until(() => document.querySelector('.viewer-top')?.innerText.includes('★★★★'))
      await page.key('Escape')
      await page.until(() => !document.querySelector('.viewer-backdrop'))
    })
    await step('second page, then search by name', async () => {
      await page.press('Next')
      await page.until(() => location.hash.includes('from=120'))
      await page.until(() => document.querySelector('.pw-pagination').innerText.includes('121'))
      const second = await page.eval(() => [document.querySelectorAll('.media-tile').length, document.querySelector('.pw-pagination').innerText.replace(/\s+/g, ' ')])
      await fill('input[placeholder="Search files…"]', 'IMG_9999')
      await page.until(() => document.querySelectorAll('.media-tile').length === 1)
      return second.join(', ')
    })
    await step('a file that is not really a photo', async () => {
      await page.click('.media-tile')
      await page.text('This photo could not be loaded')
      await page.press('Close (Esc)')
    })
    await step('export, settings, admin, profile, catalogue exchange', async () => {
      const folder = await page.eval(() => location.hash.split('/')[2].split('?')[0])
      const seen = []
      for (const [hash, text] of [[`#/processed/${folder}/export`, 'Destination'], [`#/processed/${folder}/groups`, 'Nobody is named in this folder yet'], [`#/processed/${folder}/grouping`, 'Not sorted yet'], ['#/settings', 'Save changes'], ['#/admin', 'Admin'], ['#/profile', 'Display name'], ['#/settings/catalogues', 'Folder to publish'], ['#/reference', 'Enroll a person']]) {
        await page.eval((next) => { location.hash = next }, hash)
        await page.until((wanted) => document.querySelector('.pw-main').innerText.toLowerCase().includes(wanted.toLowerCase()), text)
        if (await page.eval(() => document.body.innerText.includes('could not be shown'))) throw new Error(`${hash} crashed`)
        seen.push(hash.split('/').pop())
      }
      return seen.join(' ')
    })
    await step('search finds the folder', async () => {
      await page.key('k', { ctrl: true })
      await page.box('.pw-palette input')
      await page.type('Day')
      await page.box('[role=option]', 'Day 1')
      await page.key('Enter')
      await page.until(() => /#\/processed\/\d+$/.test(location.hash))
    })
  }
} finally {
  console.log(results.join('\n'))
  console.log('page errors:', page.errors.length ? page.errors.slice(0, 4) : 'none')
  await page.close()
}
process.exit(results.some((line) => line.startsWith('FAIL')) ? 1 : 0)
