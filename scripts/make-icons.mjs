// Builds every app icon from the two drawn sources in apps/desktop/public/logo:
//   app-icon.svg        the icon
//   app-icon-small.svg  the same folder drawn tighter, so the star survives at 16 to 32 px
// The Tauri CLI already in the workspace does the rasterising and writes the .icns.
//
//   node scripts/make-icons.mjs

import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const logoDir = join(root, 'apps', 'desktop', 'public', 'logo')
const iconDir = join(root, 'apps', 'desktop', 'src-tauri', 'icons')
const panelDir = join(root, 'apps', 'premiere-panel', 'icons')
const tauri = createRequire(import.meta.url).resolve('@tauri-apps/cli/tauri.js')
const scratch = mkdtempSync(join(tmpdir(), 'skwad-icons-'))

/** Runs `tauri icon` into its own folder; `sizes` limits it to plain PNGs of those sizes. */
function render(source, folder, sizes) {
  const out = join(scratch, folder)
  const extra = sizes ? ['--png', sizes.join(',')] : []
  execFileSync(process.execPath, [tauri, 'icon', join(logoDir, source), '-o', out, ...extra], { stdio: 'pipe' })
  return out
}

/** ICO holding PNG entries, which every supported Windows version reads. */
function encodeIco(images) {
  const header = Buffer.alloc(6)
  header.writeUInt16LE(1, 2) // type: icon
  header.writeUInt16LE(images.length, 4)

  let offset = 6 + images.length * 16
  const entries = images.map(({ size, data }) => {
    const entry = Buffer.alloc(16)
    entry[0] = size % 256 // 0 means 256
    entry[1] = size % 256
    entry.writeUInt16LE(1, 4) // colour planes
    entry.writeUInt16LE(32, 6) // bits per pixel
    entry.writeUInt32LE(data.length, 8)
    entry.writeUInt32LE(offset, 12)
    offset += data.length
    return entry
  })

  return Buffer.concat([header, ...entries, ...images.map((image) => image.data)])
}

try {
  const full = render('app-icon.svg', 'full')
  const large = render('app-icon.svg', 'large', [48, 64, 128, 256])
  const small = render('app-icon-small.svg', 'small', [16, 23, 24, 30, 32, 46])
  const png = (folder, size) => readFileSync(join(folder, `${size}x${size}.png`))

  mkdirSync(iconDir, { recursive: true })
  for (const name of [
    '128x128.png',
    '128x128@2x.png',
    'icon.png',
    'icon.icns',
    'Square44x44Logo.png',
    'Square71x71Logo.png',
    'Square89x89Logo.png',
    'Square107x107Logo.png',
    'Square142x142Logo.png',
    'Square150x150Logo.png',
    'Square284x284Logo.png',
    'Square310x310Logo.png',
    'StoreLogo.png',
  ]) {
    copyFileSync(join(full, name), join(iconDir, name))
  }
  copyFileSync(join(small, '32x32.png'), join(iconDir, '32x32.png'))
  copyFileSync(join(small, '30x30.png'), join(iconDir, 'Square30x30Logo.png'))

  // 32 px goes first: Tauri takes the first entry as the window icon.
  const ico = [32, 16, 24, 48, 64, 128, 256].map((size) => ({ size, data: png(size <= 32 ? small : large, size) }))
  writeFileSync(join(iconDir, 'icon.ico'), encodeIco(ico))

  mkdirSync(panelDir, { recursive: true })
  copyFileSync(join(small, '23x23.png'), join(panelDir, 'panel.png'))
  copyFileSync(join(small, '46x46.png'), join(panelDir, 'panel@2x.png'))
  console.log('Wrote the app and Premiere panel icons')
} finally {
  rmSync(scratch, { recursive: true, force: true })
}
