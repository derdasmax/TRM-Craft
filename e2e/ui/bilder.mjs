// Bildschirmfotos aller Seiten: node e2e/ui/bilder.mjs <zielordner> [--dist ordner] [--alt]
import { mkdirSync } from 'node:fs'
import { chromium, open, serve } from './hilfe.mjs'
const out = process.argv[2]; const at = (n) => { const i = process.argv.indexOf(n); return i < 0 ? undefined : process.argv[i + 1] }
const alt = process.argv.includes('--alt')
mkdirSync(out, { recursive: true })
const web = await serve(at('--dist')); const b = await chromium.launch()
const MODES = [['gross', 1366, 860, 'dark'], ['kompakt', 960, 680, 'dark'], ['hell', 1366, 860, 'light']]
await Promise.all(MODES.map(async ([mode, width, height, theme]) => {
  const p = await open(b, web.url, { width, height, test: { settings: { theme } } })
  const shot = async (n) => { await p.waitForTimeout(650); await p.screenshot({ path: `${out}/${mode}-${n}.jpg`, type: 'jpeg', quality: 82 }) }
  const nav = (id) => p.locator(`nav [data-nav="${id}"]`).first().click()
  await shot('dashboard')
  for (const id of alt ? ['problems', 'security', 'diagnose', 'updates', 'settings'] : ['problems', 'network', 'updates', 'mods', 'settings']) { await nav(id); await shot(id) }
  if (alt) { await nav('console') } else await p.evaluate(() => window.__emit('app.navigate', { page: 'server', id: 's0' }))
  await p.waitForTimeout(400)
  const tabs = await p.locator('main [role=radiogroup]').first().locator('[role=radio]').allInnerTexts()
  for (let i = 0; i < tabs.length; i++) { await p.locator('main [role=radiogroup]').first().locator('[role=radio]').nth(i).click(); await shot(`server-${String(i).padStart(2, '0')}-${tabs[i].trim().toLowerCase().normalize('NFKD').replace(/[^a-z]+/g, '')}`) }
  if (!alt) { for (const pg of ['diagnose', 'storage', 'security']) { await p.evaluate((x) => window.__emit('app.navigate', { page: x }), pg); await shot(pg) } }
  if (p.errors.length) console.log(mode, [...new Set(p.errors)].slice(0, 5))
}))
await b.close(); web.close()
