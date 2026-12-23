// Screenshots of the main screens on the busy sample event, for looking at and for reviews:
//   node --experimental-strip-types tests/e2e/gallery.mjs <prefix> [screens|states|light|phone] [one screen]
// writes .data/e2e/<prefix>-*.png
import { launch } from './browser.mjs'

const [prefix = 'now', what = 'screens'] = process.argv.slice(2)
const page = await launch()
const shot = async (name) => { await page.settle(450); await page.shot(`${prefix}-${name}`) }
const at = async (hash) => { await page.eval((next) => { location.hash = next }, hash); await page.settle(350) }
const only = process.argv[4]
const SCREENS = { loaded: '#/loaded', processing: '#/processing', processed: '#/processed', faces: '#/processed/2', groups: '#/processed/2/groups', folder: '#/folder/2', person: '#/people/1', export: '#/processed/2/export', viewer: '#/folder/2?preview=1013' }
try {
  await page.open('#/loaded', 'images&rich')
  await page.eval((theme) => { localStorage.setItem('skwad.theme', theme); localStorage.setItem('skwad.layout.people', 'tiles') }, what === 'light' ? 'light' : 'dark')
  if (what === 'phone') await page.size(390, 844)
  await page.open('#/loaded', 'images&rich')
  if (what !== 'states') {
    for (const [name, hash] of Object.entries(SCREENS)) {
      if (only && name !== only) continue
      await at(hash); await shot(`${name}-${what === 'screens' ? 'dark' : what}`) }
  } else {
    await at('#/processed/2')
    await page.click('.name-picker input'); await page.type('a'); await page.key('ArrowDown'); await shot('state-picker')
    await page.key('Escape'); await page.press('One by one'); await shot('state-one')
    await at('#/processed/2/groups')
    const card = await page.box('.person-card', null, 1)
    for (let i = 0; i < 6; i++) { await page.mouse('mouseMoved', card.x - 60 + i * 18, card.y, { button: 'none', buttons: 0 }); await page.settle(40) }
    await shot('state-sweep')
    await page.click('.person-card input', null, 0); await page.click('.person-card input', null, 2); await shot('state-selected')
    await page.press('Same person'); await shot('state-merge'); await page.press('Cancel')
    await page.press('Delete selected'); await shot('state-confirm'); await page.press('Cancel')
    await page.press('More'); await shot('state-more'); await page.key('Escape')
    await at('#/folder/2'); const tile = await page.box('.media-tile', null, 7); await page.mouse('mouseMoved', tile.x, tile.y, { button: 'none', buttons: 0 }); await shot('state-tile')
    await page.click('.media-tile', null, 24); await page.settle(500); await shot('state-crowd')
    await page.key('n'); await shot('state-tagging')
    await page.key('Escape'); await page.key('Escape'); await page.key('Escape'); await page.settle(300)
    await page.key('?'); await shot('state-shortcuts'); await page.key('Escape')
    await page.key('k', { ctrl: true }); await page.box('.pw-palette input'); await page.type('a'); await shot('state-palette')
  }
} catch (error) { console.log(what, String(error.message).slice(0, 300)); await page.shot(`${prefix}-failed-${what}`) } finally {
  if (page.errors.length) console.log(what, 'errors', page.errors.slice(0, 3))
  await page.close()
}
process.exit(0)
