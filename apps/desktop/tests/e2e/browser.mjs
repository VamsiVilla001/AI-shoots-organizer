// Drives the installed Chrome or Edge over its DevTools pipe, with real mouse and keyboard
// input, against the sample workspace. Nothing to install; no fixed port.
import { spawn } from 'node:child_process'
import fs from 'node:fs'
import net from 'node:net'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { createServer } from 'vite'
import { FIRST_MEDIA, pictureFor } from '../../src/projectWorkspace/previewPeople.ts'

const root = process.env.E2E_ROOT ?? path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..')
const shots = path.join(root, '../../.data/e2e')
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const freePort = () => new Promise((resolve) => {
  const probe = net.createServer().listen(0, '127.0.0.1', () => {
    const { port } = probe.address()
    probe.close(() => resolve(port))
  })
})

/** With an address, drives that server instead of the sample workspace. */
export async function launch(site) {
  const port = await freePort()
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'skwad-e2e-'))
  // Test files run beside each other, so each has its own cache, kept for the next run.
  const vite = await createServer({ root, logLevel: 'error', cacheDir: path.join(root, 'node_modules/.vite-e2e', path.basename(process.argv[1] ?? 'run', '.mjs')), server: { port, strictPort: true, host: '127.0.0.1' } })
  if (!site) await vite.listen()

  const binary = process.env.IXG_BROWSER || [
    'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
    'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
    '/usr/bin/google-chrome',
  ].find((file) => fs.existsSync(file))
  if (!binary) throw new Error('No Chrome or Edge found: set IXG_BROWSER to its path')
  const chrome = spawn(binary, [`--user-data-dir=${path.join(profile, 'chrome')}`, '--do-not-de-elevate', '--headless=new', '--remote-debugging-pipe', '--no-first-run', '--no-default-browser-check', '--window-size=1440,900'], { stdio: ['ignore', 'ignore', 'ignore', 'pipe', 'pipe'] })

  let nextId = 1
  let buffer = ''
  const pending = new Map()
  const page = { errors: [], dialogs: [], answer: true, failing: new Set(), delays: new Map(), requests: [] }
  let sessionId
  const send = (method, params = {}) => new Promise((resolve, reject) => {
    const id = nextId++
    pending.set(id, { resolve, reject })
    chrome.stdio[3].write(`${JSON.stringify({ id, method, params, sessionId })}\0`)
  })

  // Stand-in pictures: drawn people for the busy event, numbered cards for the rest.
  const picture = (id) => {
    if (id >= FIRST_MEDIA) return pictureFor(id)
    const [w, h] = id > 100 && (id - 101) % 3 === 0 ? [1080, 1920] : [1920, 1080]
    return `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><rect width="100%" height="100%" fill="hsl(${(id * 47) % 360} 45% 45%)"/><text x="50%" y="55%" font-size="300" text-anchor="middle" fill="white" font-family="sans-serif">${id}</text></svg>`
  }
  const onEvent = async ({ method, params }) => {
    if (method === 'Fetch.requestPaused') {
      const [, kind, id] = /\/sample-media\/(\w+)\/(\d+)/.exec(params.request.url) ?? []
      page.requests.push(`${kind}/${id}`)
      if (kind === 'full' && page.delays.has(Number(id))) await sleep(page.delays.get(Number(id)))
      const failed = kind === 'full' && page.failing.has(Number(id))
      await (failed
        ? send('Fetch.failRequest', { requestId: params.requestId, errorReason: 'Failed' })
        : send('Fetch.fulfillRequest', { requestId: params.requestId, responseCode: 200, responseHeaders: [{ name: 'Content-Type', value: 'image/svg+xml' }, { name: 'Cache-Control', value: 'no-store' }], body: Buffer.from(picture(Number(id))).toString('base64') })
      ).catch(() => {}) // The page moved on.
    } else if (method === 'Input.dragIntercepted') {
      page.onDrag?.(params.data)
    } else if (method === 'Runtime.exceptionThrown') {
      page.errors.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text)
    } else if (method === 'Page.javascriptDialogOpening') {
      page.dialogs.push(params.message || params.type)
      await send('Page.handleJavaScriptDialog', { accept: page.answer })
    }
  }
  chrome.stdio[4].on('data', (chunk) => {
    buffer += chunk
    let end
    while ((end = buffer.indexOf('\0')) >= 0) {
      const message = JSON.parse(buffer.slice(0, end))
      buffer = buffer.slice(end + 1)
      if (!message.id) { void onEvent(message); continue }
      const waiting = pending.get(message.id)
      pending.delete(message.id)
      if (message.error) waiting?.reject(new Error(message.error.message))
      else waiting?.resolve(message.result)
    }
  })

  const { targetId } = await send('Target.createTarget', { url: 'about:blank' })
  sessionId = (await send('Target.attachToTarget', { targetId, flatten: true })).sessionId
  await send('Page.enable')
  await send('Runtime.enable')
  if (!site) await send('Fetch.enable', { patterns: [{ urlPattern: '*/sample-media/*' }] })

  page.eval = async (fn, ...args) => {
    const result = await send('Runtime.evaluate', { expression: `Promise.resolve((${fn})(...${JSON.stringify(args)})).then((value) => value instanceof Node ? true : value)`, awaitPromise: true, returnByValue: true, userGesture: true })
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text)
    return result.result.value
  }
  let patience = 20000
  page.until = async (fn, ...args) => {
    const started = Date.now()
    for (;;) {
      const value = await page.eval(fn, ...args).catch(() => undefined)
      if (value) return value
      if (Date.now() - started > patience) throw new Error(`Timed out waiting for ${fn} ${JSON.stringify(args)} at ${await page.hash()}`)
      await sleep(40)
    }
  }
  page.size = (width, height) => send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: width < 768 })
  /** Opens an address from nothing, as a pasted link would. */
  page.open = async (hash, flags = 'images') => {
    patience = 20000 // Several browsers share this computer; a page may take a while to start.
    await send('Page.navigate', { url: 'about:blank' })
    await sleep(50)
    await send('Page.navigate', { url: site ? `${site}/${hash}` : `http://127.0.0.1:${port}/workspace-preview.html?${flags}${hash}` })
    await page.until(() => document.readyState === 'complete' && document.querySelector('.pw-main, .auth-shell'))
    await page.eval(() => document.fonts.ready.then(() => true)) // Text still changing width moves what is being clicked.
    patience = 6000
  }
  page.navigate = async (url) => { await send('Page.navigate', { url }); await sleep(100) }
  page.reload = async () => {
    await page.eval(() => { window.beforeReload = true })
    await send('Page.reload')
    await page.until(() => !window.beforeReload && document.querySelector('.pw-main, .auth-shell'))
  }
  page.hash = () => page.eval(() => location.hash)
  page.at = (hash) => page.until((wanted) => location.hash === wanted, hash)
  page.text = (text) => page.until((wanted) => document.body.innerText.toLowerCase().includes(wanted.toLowerCase()), text)
  /** A visible element by CSS, optionally by its accessible name or text. */
  page.box = (selector, name, nth = 0) => page.until((css, wanted, index) => {
    const open = [...document.querySelectorAll('dialog[open], .pw-palette, .viewer-backdrop')].pop()
    const all = [...(open ?? document).querySelectorAll(css)].filter((el) => {
      const rect = el.getBoundingClientRect()
      return rect.width > 0 && rect.height > 0 && (wanted == null || (el.getAttribute('aria-label') ?? '') === wanted || el.textContent.trim().startsWith(wanted))
    })
    const el = all[index]
    if (!el) return null
    const inView = el.getBoundingClientRect()
    if (inView.top < 0 || inView.bottom > innerHeight) el.scrollIntoView({ block: 'center' })
    const rect = el.getBoundingClientRect()
    return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2, width: rect.width, height: rect.height }
  }, selector, name ?? null, nth)
  page.mouse = (type, x, y, extra = {}) => send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons: type === 'mouseReleased' ? 0 : 1, clickCount: 1, ...extra })
  page.clickAt = async (x, y, extra) => {
    await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y })
    await page.mouse('mousePressed', x, y, extra)
    await page.mouse('mouseReleased', x, y, extra)
  }
  page.click = async (selector, name, nth, extra) => {
    const box = await page.box(selector, name, nth)
    await page.clickAt(box.x, box.y, extra)
  }
  page.press = (name, nth) => page.click('button, [role=option]', name, nth)
  page.key = async (key, { alt, ctrl, shift } = {}) => {
    const modifiers = (alt ? 1 : 0) + (ctrl ? 2 : 0) + (shift ? 8 : 0)
    const codes = { Escape: 27, Enter: 13, Tab: 9, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, ' ': 32 }
    const text = key === 'Enter' ? '\r' : key.length === 1 && !ctrl && !alt ? key : undefined
    const code = codes[key] ?? key.toUpperCase().charCodeAt(0)
    await send('Input.dispatchKeyEvent', { type: 'keyDown', key, text, modifiers, windowsVirtualKeyCode: code })
    await send('Input.dispatchKeyEvent', { type: 'keyUp', key, modifiers, windowsVirtualKeyCode: code })
  }
  /** Drags one element onto another of the same kind, as the browser itself would. */
  page.drag = async (selector, from, onto) => {
    const a = await page.box(selector, null, from), b = await page.box(selector, null, onto)
    await send('Input.setInterceptDrags', { enabled: true })
    const started = new Promise((resolve) => { page.onDrag = resolve })
    await page.mouse('mouseMoved', a.x, a.y, { button: 'none', buttons: 0 })
    await page.mouse('mousePressed', a.x, a.y)
    await page.mouse('mouseMoved', a.x + 12, a.y + 4)
    await page.mouse('mouseMoved', a.x + 24, a.y + 8)
    const data = await started
    for (const type of ['dragEnter', 'dragOver', 'drop']) await send('Input.dispatchDragEvent', { type, x: b.x, y: b.y, data })
    await page.mouse('mouseReleased', b.x, b.y)
    await send('Input.setInterceptDrags', { enabled: false })
  }
  page.type = (text) => send('Input.insertText', { text })
  page.wheel = (x, y, deltaY) => send('Input.dispatchMouseEvent', { type: 'mouseWheel', x, y, deltaX: 0, deltaY })
  page.touch = (type, points) => send('Input.dispatchTouchEvent', { type, touchPoints: points })
  page.shot = async (name) => {
    fs.mkdirSync(shots, { recursive: true })
    const { data } = await send('Page.captureScreenshot', { format: 'png' })
    fs.writeFileSync(path.join(shots, `${name}.png`), Buffer.from(data, 'base64'))
  }
  page.settle = sleep
  page.close = async () => {
    const exited = new Promise((resolve) => chrome.once('exit', resolve))
    chrome.kill()
    await Promise.race([exited, sleep(3000)])
    await vite.close()
    // Chrome's helpers can hold a file a moment longer; a temporary folder left behind is no failure.
    try { fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }) } catch { /* Windows clears it. */ }
  }
  await page.size(1440, 900)
  return page
}
