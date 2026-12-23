// Fit from phone to desktop: T11.
// The cases are listed in docs/navigation/USER_JOURNEYS.md. Run: npm run test:e2e
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { page } from './setup.mjs'

test('T11 screens fit from phone to desktop, in both themes', async () => {
  const spills = []
  await page.open('#/loaded')
  for (const [width, height] of [[375, 812], [1024, 680], [1920, 1080]]) {
    await page.size(width, height)
    const theme = width === 1920 ? 'light' : 'dark'
    await page.eval((next) => localStorage.setItem('skwad.theme', next), theme)
    await page.open('#/loaded')
    for (const hash of ['#/loaded', '#/processed/2', '#/processed/2/groups', '#/folder/2', '#/people/1', '#/processed/2/export', '#/settings', '#/reference', '#/profile']) {
      await page.eval((next) => { location.hash = next }, hash); await page.settle(220)
      const over = await page.eval(() => { const main = document.querySelector('.pw-main'); return Math.max(document.documentElement.scrollWidth - innerWidth, main.scrollWidth - main.clientWidth) })
      if (over > 1) spills.push(`${hash} at ${width}: ${over}px`)
      if (width === 375 || width === 1920) await page.shot(`${width}${hash.replace(/[#/]+/g, '-')}`)
    }
  }
  await page.size(1440, 900)
  assert.deepEqual(spills, [])
})
