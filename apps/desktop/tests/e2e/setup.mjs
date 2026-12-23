// Shared by the end-to-end files. Each one starts its own browser and server.
import assert from 'node:assert/strict'
import { after, afterEach, before } from 'node:test'
import { launch } from './browser.mjs'

export let page
before(async () => { page = await launch() })
after(() => page?.close())
afterEach(() => {
  const errors = page.errors.splice(0)
  page.failing.clear(); page.delays.clear(); page.dialogs.length = 0; page.answer = true
  assert.deepEqual(errors, [], 'nothing threw in the page')
})

export const TILE = '.media-tile'
export const viewerOpen = () => page.until(() => document.querySelector('.viewer-backdrop'))
export const viewerShut = () => page.until(() => !document.querySelector('.viewer-backdrop'))
export const photoReady = () => page.until(() => document.querySelector('.viewer-stage img:not(.viewer-placeholder):not(.viewer-pending)'))
export const count = () => page.eval(() => document.querySelector('.viewer-count')?.textContent)
export const selected = () => page.eval(() => document.querySelector('.pw-selection strong')?.textContent ?? null)
export const scrollTop = () => page.eval(() => document.querySelector('.pw-main').scrollTop)
export const focusedText = () => page.eval(() => document.activeElement?.innerText || document.activeElement?.getAttribute('aria-label'))
export const historyLength = () => page.eval(() => history.length)
