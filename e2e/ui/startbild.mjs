// Zeichnet die Startanimation Bild für Bild auf: node e2e/ui/startbild.mjs <zielordner> [voll|kurz] [--hell] [--hz 60]
import { mkdirSync } from 'node:fs'
import { join, resolve, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'
import { chromium, serve } from './hilfe.mjs'

const here = dirname(fileURLToPath(import.meta.url))
const [out = 'startbild', mode = 'voll'] = process.argv.slice(2).filter((a) => !a.startsWith('--') && !/^\d+$/.test(a))
const hz = Number(process.argv[process.argv.indexOf('--hz') + 1]) || 60
const theme = process.argv.includes('--hell') ? 'light' : 'dark'
mkdirSync(out, { recursive: true })
const site = await serve()
const browser = await chromium.launch()
const page = await (await browser.newContext({ viewport: { width: 1280, height: 800 } })).newPage()
await page.route(/^https?:\/\/(?!127\.0\.0\.1)/, (r) => r.abort())
await page.addInitScript(([theme, mode]) => {
  window.__trmTest = { settings: { theme } }
  window.__TRM_BOOT__ = { version: '2.1.0', splash: mode === 'kurz' ? 'short' : 'full', theme, gpu: true }
}, [theme, mode])
await page.addInitScript({ path: join(here, 'attrappe.js') })
// Die Uhr steht still und rückt je Bild genau ein Stück vor. So entsteht ein ruckelfreier Film, egal wie schnell der Rechner ist.
const day = new Date('2026-12-28T10:00:00').getTime()
await page.clock.install({ time: day })
await page.clock.pauseAt(day + 1000)
await page.goto(site.url)
await page.waitForSelector('#splash')
const step = 1000 / hz
const total = mode === 'kurz' ? 1100 : 2700
let n = 0
await page.evaluate(() => { window.__age = new WeakMap() })
for (let t = 0; t <= total; t += step) {
  await page.evaluate((step) => {
    for (const a of document.getAnimations()) {
      const age = window.__age.get(a) ?? 0
      if (age === 0) a.pause()
      const end = a.effect.getComputedTiming().endTime
      if (Number.isFinite(end) && age >= end) { try { a.finish() } catch { /* endlos */ } } else a.currentTime = age
      window.__age.set(a, age + step)
    }
  }, step)
  await page.screenshot({ path: join(resolve(out), `${String(n++).padStart(4, '0')}.png`) })
  await page.clock.runFor(Math.round(step))
  await page.waitForTimeout(1)
}
await browser.close(); site.close()
console.log(`${n} Bilder`)
