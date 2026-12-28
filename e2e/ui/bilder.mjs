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
  if (!alt) {
    await p.evaluate(() => window.__emit('app.navigate', { page: 'server', id: 's0' })); await p.waitForTimeout(300)
    const more = async () => { await p.locator('[data-tab-more]').click(); await p.waitForTimeout(250) }
    await more(); await shot('menue-mehr'); const n = await p.locator('[role=menuitem]').count(); await p.keyboard.press('Escape')
    for (let i = 0; i < n; i++) { await more(); const it = p.locator('[role=menuitem]').nth(i); const nm = (await it.innerText()).trim().toLowerCase().replace(/[^a-z]+/g, ''); await it.click(); await shot(`server-mehr-${nm}`) }
    await nav('dashboard'); await p.locator('[data-perf]').click(); await shot('leistung'); await p.keyboard.press('Escape')
    await p.keyboard.press('Control+k'); await shot('suche'); await p.keyboard.press('Escape'); await p.waitForTimeout(300)
    await p.locator('main').getByText('QR-Code').first().click(); await shot('qr'); await p.keyboard.press('Escape'); await p.waitForTimeout(300)
    await p.locator('[data-new-server]').click(); await shot('neu-1')
    const next = p.locator('[data-wizard]').getByRole('button', { name: 'Weiter' })
    await next.click(); await shot('neu-2'); await next.click(); await p.locator('[data-wizard] input').first().fill('Survival 2'); await shot('neu-3'); await next.click(); await shot('neu-4'); await next.click(); await next.click(); await shot('neu-6')
    await p.keyboard.press('Escape'); await p.waitForTimeout(300)
    for (const [label, file] of [['Ordner importieren', 'import'], ['Modpack', 'modpack']]) { await p.locator('main').getByRole('button', { name: label }).first().click(); await shot(file); await p.keyboard.press('Escape'); await p.waitForTimeout(300) }
    const size = { width, height }
    const w = await open(b, web.url, { ...size, test: { settings: { theme }, update: true } }); await w.waitForTimeout(900); await w.screenshot({ path: `${out}/${mode}-update.jpg`, type: 'jpeg', quality: 82 }); await w.context().close()
    const o = await open(b, web.url, { ...size, test: { settings: { theme, onboardingDone: false } } }); await o.waitForTimeout(900); await o.screenshot({ path: `${out}/${mode}-willkommen.jpg`, type: 'jpeg', quality: 82 }); await o.context().close()
    const e = await open(b, web.url, { ...size, test: { settings: { theme }, servers: 0 } }); await e.waitForTimeout(700); await e.screenshot({ path: `${out}/${mode}-leer.jpg`, type: 'jpeg', quality: 82 }); await e.context().close()
  }
  if (p.errors.length) console.log(mode, [...new Set(p.errors)].slice(0, 5))
}))
await b.close(); web.close()
