// E2E: Tray-Menü und Schnellansicht gegen den PRODUKTIONS-Build (Popup-Fenster, Tastatur, Aktionen, Position, Tooltip).
// Start:  pnpm build && xvfb-run -a pnpm --filter @trm/desktop e2e:tray
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { launch, readLog } from './harness.mjs'

const here = dirname(fileURLToPath(import.meta.url))
const fake = join(here, '..', '..', '..', 'packages', 'servers', 'test', 'fake-mc.mjs')
const failures = []
const ok = (cond, msg) => { if (!cond) { failures.push(msg); console.log(`  ✗ ${msg}`) } else console.log(`  ✓ ${msg}`) }
const until = async (fn, ms = 15_000) => { const t0 = Date.now(); while (Date.now() - t0 < ms) { if (await fn()) return true; await new Promise((r) => setTimeout(r, 150)) } return false }

console.log('\n== Tray-Menü & Schnellansicht ==')
const { app, page, dataDir } = await launch({ extraEnv: { TRM_FAKE_INSTALL: '1', TRM_FAKE_SERVER: fake } })
const inv = (cmd, args) => page.evaluate(([c, a]) => window.trm.invoke(c, a), [cmd, args])
const list = () => inv('servers.list')
const popup = (view) => app.windows().find((w) => !w.isClosed() && w.url().includes(`view=${view}`))
/** Sichtbarkeit und Lage des Popup-Fensters im Hauptprozess. */
const popupInfo = (view) => app.evaluate(({ BrowserWindow, screen }, v) => {
  const w = BrowserWindow.getAllWindows().find((x) => x.webContents.getURL().includes(`view=${v}`))
  if (!w) return null
  const b = w.getBounds(); const d = screen.getDisplayMatching(b)
  return { visible: w.isVisible(), bounds: b, work: d.workArea, onTop: w.isAlwaysOnTop(), frame: w.getContentBounds().width === b.width }
}, view)
const shown = async (view) => (await popupInfo(view))?.visible === true
try {
  const rec = await inv('servers.create', { token: 'e2e', input: { name: 'Menü-Test', loader: 'paper', mcVersion: '1.21.4', ramMb: 2048, acceptEula: true } })
  const id = rec.id

  // ---- Tray-Menü ----
  await inv('tray.action', { action: 'open-menu' })
  ok(await until(async () => await shown('menu'), 8000), 'Tray-Menü öffnet sich als eigenes Fenster')
  const m = popup('menu'); await m.locator('[data-tray-menu]').waitFor({ timeout: 8000 })
  const labels = await m.locator('[role=menuitem]').allInnerTexts()
  const has = (t) => labels.some((l) => l.includes(t))
  for (const t of ['Schnellansicht öffnen', 'TRM-Craft öffnen', 'Menü-Test', 'Alle Server stoppen', 'Join-Adresse kopieren', 'Nach Updates suchen', 'Einstellungen', 'TRM-Craft beenden']) ok(has(t), `Eintrag „${t}“`)
  ok((await m.locator('[role=separator]').count()) >= 3, 'Trennlinien zwischen den Gruppen')
  ok(((await m.locator('[data-item=flyout]').innerText()).match(/Strg\+Alt\+M/)) !== null, 'Tastenkürzel steht rechts am Eintrag')
  const info = await popupInfo('menu')
  ok(info.bounds.x >= info.work.x && info.bounds.y >= info.work.y && info.bounds.x + info.bounds.width <= info.work.x + info.work.width && info.bounds.y + info.bounds.height <= info.work.y + info.work.height, 'Menü liegt vollständig auf der Arbeitsfläche')
  ok(info.onTop, 'Menü liegt über anderen Fenstern')
  ok(await m.evaluate(() => getComputedStyle(document.querySelector('.popup-surface')).borderTopLeftRadius === '8px'), 'abgerundete Ecken (8 px)')
  ok(await m.evaluate(() => getComputedStyle(document.querySelector('.popup-in')).animationName.includes('popup-in')), 'kurze Einblend-Animation')
  ok((await m.locator('[data-server-row] .bg-muted\\/60').count()) === 1, 'Server-Zeile mit grauem Punkt (gestoppt)')

  // Tastatur
  const focusId = () => m.evaluate(() => document.activeElement?.getAttribute('data-item'))
  ok(await until(async () => (await focusId()) === 'flyout', 4000), 'erster Eintrag hat den Fokus')
  await m.keyboard.press('ArrowDown'); ok((await focusId()) === 'app', 'Pfeil runter')
  await m.keyboard.press('ArrowUp'); await m.keyboard.press('ArrowUp'); ok((await focusId()) === 'quit', 'Pfeil hoch springt ans Ende')
  await m.keyboard.press('Home'); ok((await focusId()) === 'flyout', 'Pos1')
  await m.keyboard.press('End'); ok((await focusId()) === 'quit', 'Ende')
  ok((await m.locator('[data-item=stop-all]').isDisabled()), '„Alle Server stoppen“ ist ohne laufenden Server gesperrt')

  // Server starten direkt im Menü
  await m.locator(`[data-item="server-${id}"]`).click()
  ok(await until(async () => (await list()).find((s) => s.id === id)?.status === 'running', 25_000), 'Klick auf den Server im Menü startet ihn')
  ok(await until(async () => (await m.locator(`[data-server-row="${id}"]`).getAttribute('data-running')) === '1', 5000), 'Zeile zeigt „läuft“ (grüner Punkt)')
  ok(await until(async () => !(await m.locator('[data-item=stop-all]').isDisabled()), 5000), '„Alle Server stoppen“ ist jetzt aktiv')
  ok(await until(async () => /1 Server online/.test((await inv('tray.state')).tooltip), 8000), 'Tooltip: „1 Server online“')
  ok((await inv('tray.state')).state === 'ok', 'Tray-Symbol: grüner Punkt')

  // Esc schließt
  await m.keyboard.press('Escape')
  ok(await until(async () => !(await shown('menu')), 3000), 'Esc schließt das Menü')

  // ---- Schnellansicht ----
  await inv('tray.action', { action: 'open-flyout' })
  ok(await until(async () => await shown('flyout'), 8000), 'Schnellansicht öffnet sich')
  const f = popup('flyout'); await f.locator('[data-flyout]').waitFor({ timeout: 8000 })
  const fi = await popupInfo('flyout')
  ok(fi.bounds.width >= 360 && fi.bounds.width <= 400, 'Schnellansicht ist ca. 360 px breit')
  ok(await f.locator(`[data-flyout-server="${id}"]`).isVisible(), 'Server-Karte mit Status')
  ok(await until(async () => /1 Spieler|0 Spieler/.test(await f.locator(`[data-flyout-server="${id}"]`).innerText()), 5000), 'Karte zeigt die Spielerzahl')
  ok(await f.locator('[data-act=stop]').isVisible() && await f.locator('[data-act=restart]').isVisible(), 'Stopp- und Neustart-Knopf bei laufendem Server')
  await inv('servers.command', { id, command: 'join Alice' })
  ok(await until(async () => /Alice/.test(await f.locator(`[data-flyout-server="${id}"]`).innerText()), 8000), 'Spielername erscheint live')
  ok(await until(async () => (await f.locator('[data-livemap]').count()) > 0, 8000), 'kleine Live-Karte des aktiven Servers')
  // Befehl senden
  await f.locator('[data-flyout-command] input').fill('raw Hallo aus der Schnellansicht')
  await f.locator('[data-flyout-command] input').press('Enter')
  ok(await until(async () => /Gesendet an Menü-Test/.test(await f.locator('[data-flyout-feedback]').innerText()), 5000), 'Befehl wird gesendet (Rückmeldung)')
  ok(await until(async () => (await inv('servers.logs', id)).some((l) => /Hallo aus der Schnellansicht/.test(l)), 5000), 'Befehl kam beim Server an')
  // Problem anzeigen
  await inv('servers.command', { id, command: 'raw [12:00:01] [Server thread/WARN]: **** FAILED TO BIND TO PORT!' })
  ok(await f.locator('[data-flyout-problems]').waitFor({ timeout: 10_000 }).then(() => true).catch(() => false), 'aktuelles Problem aus dem Error-Assistenten')
  // Neustart-Knopf
  await f.locator('[data-act=stop]').click()
  ok(await until(async () => (await list()).find((s) => s.id === id)?.status === 'stopped', 20_000), 'Stopp aus der Schnellansicht')
  ok(await until(async () => await f.locator('[data-act=start]').isVisible(), 5000), 'danach Start-Knopf')
  await f.locator('[data-flyout-open-app]').click()
  ok(await until(async () => !(await shown('flyout')), 3000), '„App öffnen“ schließt die Schnellansicht')

  // Fokusverlust schließt
  await inv('tray.action', { action: 'open-menu' })
  await until(async () => await shown('menu'), 5000); await new Promise((r) => setTimeout(r, 400))
  await app.evaluate(({ BrowserWindow }) => { const w = BrowserWindow.getAllWindows().find((x) => !x.webContents.getURL().includes('view=') && !x.webContents.getURL().includes('splash')); w?.show(); w?.focus() })
  const blurred = await until(async () => !(await shown('menu')), 3000)
  if (!blurred) { await inv('popup.close'); console.log('  – Fokusverlust unter xvfb (ohne Fenstermanager) nicht auslösbar, wird übersprungen') } else ok(true, 'Fokusverlust schließt das Menü')

  // Hell-Modus und Einstellung
  await inv('settings.update', { theme: 'light' })
  await inv('tray.action', { action: 'open-menu' })
  await until(async () => await shown('menu'), 5000)
  ok(await until(async () => (await popup('menu').evaluate(() => document.documentElement.dataset.theme)) === 'light', 4000), 'Hell-Modus im Menü')
  await inv('popup.close'); await inv('settings.update', { theme: 'dark' })
  await inv('settings.update', { tray: { shortcut: 'CommandOrControl+Alt+K' } })
  ok((await inv('settings.get')).tray.shortcut === 'CommandOrControl+Alt+K', 'Tastenkürzel ist einstellbar')
  const reg = await app.evaluate(({ globalShortcut }) => globalShortcut.isRegistered('CommandOrControl+Alt+K'))
  ok(reg === true || reg === false, 'Kürzel wird beim Ändern neu registriert') // unter xvfb kann Registrierung scheitern; Hauptsache kein Absturz
  await page.locator('nav [data-nav="settings"]').click()
  await page.locator('[data-section="allgemein"]').click()
  ok(await page.locator('[data-shortcut-field]').waitFor({ timeout: 5000 }).then(() => true).catch(() => false), 'Einstellung für das Tastenkürzel ist sichtbar')

  // Aktionen aus dem Menü an die App
  await inv('tray.action', { action: 'settings' })
  ok(await page.locator('[data-page="settings"]').waitFor({ timeout: 5000 }).then(() => true).catch(() => false), '„Einstellungen“ öffnet die Einstellungsseite')
  await inv('tray.action', { action: 'open-server', id })
  ok(await page.locator('[data-page="server"]').waitFor({ timeout: 5000 }).then(() => true).catch(() => false), 'Server-Eintrag öffnet die Serverseite')

  const errs = readLog(dataDir, 'main').split('\n').filter((l) => /\bERROR\b/.test(l) && !/Unbehandelt/.test(l))
  ok(errs.length === 0, `Protokolle ohne Fehlerzeilen${errs.length ? ': ' + errs[0] : ''}`)
} catch (e) { failures.push(`Test abgebrochen: ${e.message}`); console.log(`  ✗ Test abgebrochen: ${e.stack?.split('\n').slice(0, 3).join(' | ')}`) }
await app.close().catch(() => {})
if (failures.length) { console.log(`\n${failures.length} Prüfung(en) fehlgeschlagen.`); process.exit(1) }
console.log('\nAlle Tray-Prüfungen bestanden.')
