// Fehlersimulation gegen den PRODUKTIONS-Build: Antwortet ein Aufruf nie oder mit Fehler, muss jede Seite Laden, Leer oder Fehler zeigen, nie eine leere Fläche.
// Die Simulation (TRM_SIMULATE) wirkt nur in nicht gepackten Builds.
// Start:  pnpm build && xvfb-run -a pnpm --filter @trm/desktop e2e:faults
import { launch, readLog, visibleContent, waitVisible } from './harness.mjs'

const failures = []
const ok = (cond, msg) => { if (!cond) { failures.push(msg); console.log(`  ✗ ${msg}`) } else console.log(`  ✓ ${msg}`) }
const main = (page) => page.evaluate(() => document.querySelector('main')?.innerText.replace(/\s+/g, ' ').slice(0, 2000) ?? '')
const click = (page, id) => page.locator(`nav [data-nav="${id}"]`).click({ timeout: 4000 })

/** Startet mit simuliertem Fehler. Gibt Funktionen zurück, um Zustände abzuwarten. */
async function scenario(name, sim, body, opts = {}) {
  console.log(`\n== ${name} (TRM_SIMULATE=${sim}) ==`)
  const { app, page, dataDir } = await launch({ servers: 2, extraEnv: { TRM_SIMULATE: sim }, skipWait: true })
  try { await body(page, dataDir) } catch (e) { ok(false, `${name}: Test abgebrochen – ${e.message.split('\n')[0]}`) } finally { await app.close() }
  if (opts.log) { const l = readLog(dataDir, opts.log.file); ok(opts.log.re.test(l), `${name}: ${opts.log.msg}`) }
}
const noEmpty = async (page, label) => ok((await page.evaluate(() => (document.body.innerText || '').trim().length)) > 20, `${label}: Fenster ist nie leer`)
const welcome = async (page) => { await page.getByText("Los geht's").click({ timeout: 3000 }).catch(() => {}); await page.locator('[data-overlay="wizard"]').waitFor({ timeout: 1500 }).then(() => page.keyboard.press('Escape')).then(() => page.locator('[data-overlay="wizard"]').waitFor({ state: 'detached', timeout: 3000 })).catch(() => {}) }

// 1. Start: Serverliste antwortet nie -> nach spätestens ~11 s Fehlerzustand mit „Erneut versuchen“, Menü bedienbar
await scenario('Serverliste antwortet nie', 'servers.list=hang', async (page) => {
  await noEmpty(page, 'sofort')
  await page.waitForSelector('nav [data-nav="dashboard"]', { timeout: 15_000 })
  await welcome(page)
  const alert = page.getByRole('alert').filter({ hasText: /Serverliste/ }).first()
  ok(await alert.waitFor({ timeout: 4000 }).then(() => true).catch(() => false), 'Fehlermeldung „Serverliste konnte nicht geladen werden“ erscheint')
  ok(await page.getByRole('button', { name: 'Erneut versuchen' }).first().isVisible(), '„Erneut versuchen“ ist sichtbar')
  ok(await page.getByRole('button', { name: 'Details kopieren' }).first().isVisible(), '„Details kopieren“ ist sichtbar')
  await click(page, 'settings'); ok((await waitVisible(page)).ok, 'Menü bleibt bedienbar: Einstellungen öffnen sich')
}, { log: { file: 'main', re: /Befehl servers\.list war langsam|Start v/, msg: 'main.log vorhanden' } })

// 2. Start: Einstellungen/App-Info scheitern, Update-Stand hängt -> App startet trotzdem mit Standardwerten
await scenario('Einstellungen, App-Info und Update-Stand scheitern', 'settings.get=fail,app.info=fail,updater.getState=hang', async (page, dataDir) => {
  await page.waitForSelector('nav [data-nav="dashboard"]', { timeout: 15_000 })
  await welcome(page)
  ok((await waitVisible(page, 4000)).ok, 'Dashboard zeigt trotzdem Inhalt')
  await click(page, 'updates'); ok((await waitVisible(page)).ok, 'Updates-Seite zeigt Inhalt')
}, { log: { file: 'main', re: /Befehl settings\.get fehlgeschlagen/, msg: 'fehlgeschlagener Befehl steht in main.log' } })

// 3. Spielerliste antwortet nie -> erst Laden, dann Fehlerzustand
await scenario('Spielerliste antwortet nie', 'players.list=hang', async (page) => {
  await page.waitForSelector('nav [data-nav="dashboard"]', { timeout: 15_000 }); await welcome(page)
  await click(page, 'players')
  ok(await page.locator('main [data-state="loading"]').first().waitFor({ timeout: 3000 }).then(() => true).catch(() => false), 'Ladezustand (Skeleton) erscheint zuerst')
  ok(await page.locator('main [data-state="error"]').first().waitFor({ timeout: 14_000 }).then(() => true).catch(() => false), 'nach ~10 s erscheint der Fehlerzustand')
  ok(/Zeitüberschreitung/.test(await main(page)), 'Fehlertext nennt die Zeitüberschreitung')
  ok(await page.getByRole('button', { name: 'Erneut versuchen' }).first().isVisible(), '„Erneut versuchen“ ist da')
  await click(page, 'dashboard'); ok((await waitVisible(page)).ok, 'Wechsel zu einer anderen Seite funktioniert danach')
})

// 4. Mehrere Listen scheitern -> je Reiter ein Fehlerzustand, nie leer
await scenario('Listen liefern Fehler', 'backups.list=fail,worlds.list=fail,schedules.list=fail,files.list=fail,net.info=fail,mods.installed=fail', async (page) => {
  await page.waitForSelector('nav [data-nav="dashboard"]', { timeout: 15_000 }); await welcome(page)
  for (const id of ['backups', 'network', 'mods']) {
    await click(page, id)
    ok(await page.locator('main [data-state="error"]').first().waitFor({ timeout: 4000 }).then(() => true).catch(() => false), `„${id}“ zeigt einen Fehlerzustand`)
  }
  for (const tab of ['Welten', 'Zeitpläne', 'Dateien']) {
    await page.locator('main').getByRole('radio', { name: new RegExp(`^${tab}`) }).first().click({ timeout: 3000 })
    ok(await page.locator('main [data-state="error"]').first().waitFor({ timeout: 4000 }).then(() => true).catch(() => false), `Reiter „${tab}“ zeigt einen Fehlerzustand`)
  }
}, { log: { file: 'main', re: /Befehl backups\.list fehlgeschlagen/, msg: 'Fehler stehen in main.log' } })

// 5. Langsame Antwort -> Ladezustand, danach Inhalt
await scenario('Backups laden langsam', 'backups.list=slow:2500', async (page) => {
  await page.waitForSelector('nav [data-nav="dashboard"]', { timeout: 15_000 }); await welcome(page)
  await click(page, 'backups')
  ok(await page.locator('main [data-state="loading"]').first().waitFor({ timeout: 2000 }).then(() => true).catch(() => false), 'Ladezustand sichtbar')
  ok(await page.locator('main [data-state="loading"]').first().waitFor({ state: 'detached', timeout: 6000 }).then(() => true).catch(() => false), 'Ladezustand verschwindet')
  ok(/Sicherung|Backup/i.test(await main(page)) && !(await page.locator('main [data-state="error"]').count()), 'danach kommt der leere Zustand oder die Liste, kein Fehler')
})

// 6. Wächter: Unsichtbare oder leere Seite wird repariert
await scenario('Wächter gegen leere Seiten', '', async (page, dataDir) => {
  await page.waitForSelector('nav [data-nav="dashboard"]', { timeout: 15_000 }); await welcome(page)
  await click(page, 'settings'); await waitVisible(page)
  // a) Animation „hängt“: Seite bleibt bei Deckkraft 0
  await page.evaluate(() => { const el = document.querySelector('main [data-page]'); el.style.setProperty('opacity', '0', 'important') })
  await page.waitForTimeout(1500)
  ok((await visibleContent(page)).ok, 'unsichtbare Seite (opacity 0) wird nach 250 ms sichtbar erzwungen')
  // b) Seite hat keinen Inhalt mehr (z. B. Renderfehler ohne Fehlergrenze)
  await click(page, 'updates'); await waitVisible(page)
  await page.evaluate(() => { const el = document.querySelector('main [data-page]'); el.replaceChildren() })
  const t0 = Date.now()
  const back = await waitVisible(page, 6000)
  ok(back.ok, `leere Seite wird neu aufgebaut und zeigt wieder Inhalt (nach ${Date.now() - t0} ms)`)
}, { log: { file: 'renderer', re: /sichtbar erzwungen/, msg: 'Vorfall steht in renderer.log' } })

console.log(failures.length ? `\n${failures.length} Prüfung(en) fehlgeschlagen:\n${failures.map((f) => ' - ' + f).join('\n')}` : '\nAlle Fehler-Szenarien bestanden.')
process.exit(failures.length ? 1 : 0)
