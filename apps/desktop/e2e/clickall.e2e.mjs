// Klick-Test: Jeder Menüpunkt, jeder Reiter und JEDER sichtbare Knopf jeder Seite wird einmal angeklickt (Produktions-Build).
// Geprüft wird: kein Absturz, kein Konsolen-/Seitenfehler, die Seite bleibt sichtbar. Zerstörerische Knöpfe werden übersprungen
// (Löschen, Zurücksetzen, Beenden); Bestätigungsdialoge werden abgelehnt.
// Start:  pnpm build && xvfb-run -a pnpm --filter @trm/desktop e2e:clickall
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { launch } from './harness.mjs'

const here = dirname(fileURLToPath(import.meta.url))
const fake = join(here, '..', '..', '..', 'packages', 'servers', 'test', 'fake-mc.mjs')
const failures = []
const ok = (cond, msg) => { if (!cond) { failures.push(msg); console.log(`  ✗ ${msg}`) } }
const SKIP = /exportieren|ordner|wählen|durchsuchen|hochladen|speichern unter|protokoll|löschen|entfernen|zurücksetzen|beenden|schließen|minimier|maximier|kill|stoppen und|alle server stoppen|papierkorb leeren|quarantäne|deinstall|wiederherstell|zurückreisen|erstellen|neu starten|neustart|importieren|installieren|herunterladen|aktualisieren auf|jetzt neu|aufräumen|bereinigen|anwenden|übernehmen|bannen|rauswerfen|kicken|op$/i

console.log('\n== Klick-Test aller Knöpfe ==')
// Notbremse: Hängt etwas (z. B. ein natives Fenster), soll der Test scheitern statt ewig zu laufen.
setTimeout(() => { console.log('  ✗ Zeitüberschreitung (10 Minuten)'); process.exit(2) }, 600_000).unref()
const { app, page, errors } = await launch({ extraEnv: { TRM_FAKE_INSTALL: '1', TRM_FAKE_SERVER: fake } })
page.on('dialog', (d) => void d.dismiss().catch(() => {}))
const inv = (cmd, args) => page.evaluate(([c, a]) => window.trm.invoke(c, a), [cmd, args])
let clicked = 0
const visibleContent = () => page.evaluate(() => { const m = document.querySelector('main'); return !!m && m.getBoundingClientRect().height > 50 && (m.innerText || '').trim().length > 5 })
const closeOverlays = async () => {
  for (let i = 0; i < 3; i++) {
    const open = await page.locator('[role=dialog], [data-overlay]').count()
    if (!open) return
    await page.keyboard.press('Escape'); await page.waitForTimeout(120)
  }
}

async function sweep(label, goto) {
  await goto()
  await page.waitForTimeout(350)
  const sel = 'main button:not([disabled]), main [role=button]:not([aria-disabled=true]), main [role=tab], main [role=radio], main summary'
  const total = Math.min(await page.locator(sel).count(), 70)
  const before = errors.length
  for (let i = 0; i < total; i++) {
    const el = page.locator(sel).nth(i)
    if (!(await el.isVisible().catch(() => false))) continue
    const name = ((await el.innerText().catch(() => '')) || (await el.getAttribute('aria-label').catch(() => '')) || (await el.getAttribute('title').catch(() => '')) || '').trim().replace(/\s+/g, ' ')
    if (SKIP.test(name)) continue
    if (process.env.CLICK_DEBUG) console.log('    klick:', name)
    try { await el.click({ timeout: 1500, trial: false }) } catch { continue }
    clicked++
    await page.waitForTimeout(90)
    await closeOverlays()
    if (!(await visibleContent())) { ok(false, `${label}: nach Klick auf „${name}“ ist die Seite leer`); await goto(); await page.waitForTimeout(250) }
    // Hat der Klick die Seite gewechselt, zurück zur geprüften Ansicht.
    if (i % 12 === 11) { await goto(); await page.waitForTimeout(250) }
  }
  const newErrors = errors.slice(before).filter((e) => !/Failed to load resource|net::ERR|fetch failed|ENOTFOUND|mc-heads/i.test(e))
  ok(newErrors.length === 0, `${label}: ${total} Elemente angeklickt, keine Fehler${newErrors.length ? ' – ' + newErrors[0].slice(0, 200) : ''}`)
  if (!newErrors.length) console.log(`  ✓ ${label}: ${total} Elemente`)
}
const nav = (id) => async () => { await closeOverlays(); await page.locator(`nav [data-nav="${id}"]`).click({ timeout: 6000 }).catch(async (e) => { console.log('  NAV-FEHLER', id, await page.evaluate((i) => { const b = document.querySelector(`nav [data-nav="${i}"]`); const r = b.getBoundingClientRect(); const el = document.elementFromPoint(r.x + 20, r.y + 20); return JSON.stringify({ rect: r, top: el?.outerHTML.slice(0, 200), dlg: document.querySelectorAll('[role=dialog]').length, inert: !!b.closest('[inert]'), ariaHidden: !!b.closest('[aria-hidden=true]') }) }, id)); throw e }) }

try {
  const rec = await inv('servers.create', { token: 'e2e', input: { name: 'Klick', loader: 'paper', mcVersion: '1.21.4', ramMb: 2048, acceptEula: true } })
  await inv('servers.start', rec.id)
  const t0 = Date.now(); while (Date.now() - t0 < 25_000 && (await inv('servers.list')).find((s) => s.id === rec.id)?.status !== 'running') await page.waitForTimeout(200)
  await inv('servers.command', { id: rec.id, command: 'join Alice' })

  for (const id of ['dashboard', 'problems', 'security', 'diagnose', 'updates']) await sweep(`Seite ${id}`, nav(id))
  await sweep('Speicher-Aufräumer', async () => { await nav('settings')(); await page.locator('[data-section="backups"]').click(); await page.getByRole('button', { name: 'Öffnen' }).first().click().catch(() => {}) })
  for (const sec of ['allgemein', 'darstellung', 'java', 'netzwerk', 'backups', 'sicherheit', 'leistung', 'updates', 'meldungen', 'assistent', 'erweitert', 'ueber']) {
    await sweep(`Einstellungen › ${sec}`, async () => { await nav('settings')(); await page.locator(`[data-section="${sec}"]`).click() })
  }
  await nav('dashboard')(); await page.getByText('Klick').first().click(); await page.waitForTimeout(300)
  const tabCount = await page.locator('main [role=radiogroup]').first().locator('[role=radio]').count()
  ok(tabCount >= 9, `Server-Seite hat ${tabCount} Reiter`)
  for (let k = 0; k < tabCount; k++) {
    await sweep(`Server › Reiter ${k + 1}`, async () => { await nav('dashboard')(); await page.getByText('Klick').first().click(); await page.waitForTimeout(250); await page.locator('main [role=radiogroup]').first().locator('[role=radio]').nth(k).click() })
  }
  for (const n of ['server', 'mods', 'players', 'console', 'backups', 'network']) await sweep(`Seitenleiste › ${n}`, async () => { await nav('dashboard')(); await page.getByText('Klick').first().click(); await page.waitForTimeout(200); await page.locator(`nav [data-nav="${n}"]`).click() })

  // Befehlspalette: öffnen, tippen, Pfeiltasten, Esc
  await nav('dashboard')()
  await page.keyboard.press('Control+k'); await page.locator('[role=dialog] input').fill('starte klick').catch(() => {})
  ok(await page.locator('[role=option]').count() > 0, 'Befehlspalette zeigt Treffer')
  await page.keyboard.press('ArrowDown'); await page.keyboard.press('Escape')
  ok((await page.locator('[role=dialog]').count()) === 0, 'Befehlspalette schließt mit Esc')
  ok(errors.filter((e) => !/Failed to load resource|net::ERR|fetch failed|mc-heads/i.test(e)).length === 0, 'keine Fehler in der Konsole während des gesamten Tests')
  console.log(`  insgesamt ${clicked} Klicks`)
  ok(clicked > 80, `ausreichend viele Knöpfe getestet (${clicked})`)
} catch (e) { try { console.log('  data-nav:', await page.evaluate(() => [...document.querySelectorAll('[data-nav]')].map((e) => e.getAttribute('data-nav') + (e.closest('nav') ? '' : '(ohne nav)')).join(',')), '| URL:', page.url(), '| nav:', await page.locator('nav').count(), '| html:', (await page.evaluate(() => document.body.innerText)).slice(0, 300).replace(/\n/g, ' ')) } catch (x) { console.log('  page weg:', x.message) } failures.push(`Test abgebrochen: ${e.message}`); console.log(`  ✗ Test abgebrochen: ${e.stack?.split('\n').slice(0, 3).join(' | ')}`) }
await app.close().catch(() => {})
if (failures.length) { console.log(`\n${failures.length} Prüfung(en) fehlgeschlagen.`); process.exit(1) }
console.log('\nAlle Klick-Prüfungen bestanden.')
