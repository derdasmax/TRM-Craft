// Leitet alle Programmsymbole aus dem Logo ab: node scripts/icons.mjs
// Quelle ist assets/brand/TRMservices-Logos/statisch/TRM-Craft. Gezeichnet wird mit Chromium (Playwright).
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const { chromium } = createRequire(import.meta.url)('playwright')
const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const src = join(root, 'assets/brand/TRMservices-Logos/statisch/TRM-Craft')
const icons = join(root, 'crates/trm-desktop/icons')
const png = (n) => join(src, 'png', `TRM-Craft-${n}.png`)
mkdirSync(join(icons, 'tray'), { recursive: true })

for (const n of [16, 24, 32, 48, 64, 128, 256, 512]) copyFileSync(png(n), join(icons, `${n}x${n}.png`))
copyFileSync(png(256), join(icons, '128x128@2x.png'))
copyFileSync(png(512), join(icons, 'icon.png'))
copyFileSync(join(src, 'TRM-Craft.ico'), join(icons, 'icon.ico'))
const svg = readFileSync(join(src, 'TRM-Craft.svg'), 'utf8')
writeFileSync(join(root, 'apps/ui/public/logo.svg'), svg)
writeFileSync(join(icons, 'icon.svg'), svg)
copyFileSync(png(32), join(root, 'apps/ui/public/favicon.png'))

// Tray: das Zeichen, dazu unten rechts ein Punkt. Grün: Ein Server läuft. Gelb: Es gibt ein Problem.
const browser = await chromium.launch()
const page = await browser.newPage()
const inner = svg.replace(/^[\s\S]*?<svg[^>]*>/, '').replace('</svg>', '')
for (const [name, color] of [['none', ''], ['ok', '#3DDC84'], ['warn', '#FFC94D']]) {
  for (const n of [16, 32, 48]) {
    // Auf 16 Pixeln muss der Punkt größer sein, sonst verschwindet er.
    const r = n === 16 ? 44 : 36
    const c = 200 - r
    const hole = color ? `<mask id="h"><rect width="200" height="200" fill="#fff"/><circle cx="${c}" cy="${c}" r="${r + 14}" fill="#000"/></mask>` : ''
    const dot = color ? `<circle cx="${c}" cy="${c}" r="${r}" fill="${color}"/>` : ''
    await page.setViewportSize({ width: n, height: n })
    await page.setContent(`<style>body{margin:0}svg{display:block}</style><svg width="${n}" height="${n}" viewBox="0 0 200 200">${hole}<g ${color ? 'mask="url(#h)"' : ''}>${inner}</g>${dot}</svg>`)
    await page.screenshot({ path: join(icons, 'tray', `${name}-${n}.png`), omitBackground: true })
  }
}
await browser.close()
