// E2E-Test gegen den PRODUKTIONS-Build (apps/desktop/dist): klickt jeden Menüpunkt an, ohne und mit Servern,
// prüft Überdeckungen, schnelles Umschalten, wichtige Knöpfe, das Verschieben des Fensters und ruhiges Rendern.
// Start:  pnpm build && pnpm --filter @trm/desktop e2e        (unter Linux mit: xvfb-run -a pnpm --filter @trm/desktop e2e)
import { createRequire } from 'node:module'
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { _electron } from 'playwright-core'

const require = createRequire(import.meta.url)
const electronPath = require('electron')
const appDir = join(dirname(fileURLToPath(import.meta.url)), '..')
const failures = []
const ok = (cond, msg) => { if (!cond) { failures.push(msg); console.log(`  ✗ ${msg}`) } else console.log(`  ✓ ${msg}`) }

const NAV = [
  { id: 'dashboard', page: 'dashboard' },
  { id: 'server', page: 'server', tab: 'settings' },
  { id: 'mods', page: 'server', tab: 'mods' },
  { id: 'players', page: 'server', tab: 'players' },
  { id: 'console', page: 'server', tab: 'console' },
  { id: 'backups', page: 'server', tab: 'backups' },
  { id: 'network', page: 'server', tab: 'network' },
  { id: 'problems', page: 'problems' },
  { id: 'security', page: 'security' },
  { id: 'diagnose', page: 'diagnose' },
  { id: 'updates', page: 'updates' },
  { id: 'settings', page: 'settings' },
]

const rec = (id, name) => ({ id, name, edition: 'java', loader: 'paper', mcVersion: '1.21.4', port: 25565, ramMb: 1024, jvmPreset: 'aikar', javaMajor: 21, launch: { type: 'jar', jar: 'server.jar' }, crossplay: false, limits: { priority: 'normal' }, backup: { keep: 10 }, notify: { desktop: true, discord: false, joins: false }, autoRestart: true, autostart: false, eulaAcceptedAt: null, createdAt: new Date().toISOString() })

async function launch(withServers) {
  const home = mkdtempSync(join(tmpdir(), 'trm-e2e-'))
  const dataRoot = process.platform === 'win32' ? home : home
  mkdirSync(join(dataRoot, 'TRM-Craft'), { recursive: true })
  if (withServers) writeFileSync(join(dataRoot, 'TRM-Craft', 'servers.json'), JSON.stringify({ servers: [rec('s-0001', 'Test Eins'), rec('s-0002', 'Test Zwei')] }))
  const env = { ...process.env, TRM_TEST_WEAK_ENCRYPTION: '1', XDG_CONFIG_HOME: home, APPDATA: home, TRM_DATA_DIR: join(dataRoot, 'TRM-Craft') }
  const app = await _electron.launch({ executablePath: electronPath, args: process.platform === 'linux' ? ['--no-sandbox', appDir] : [appDir], env })
  let page
  for (let i = 0; i < 150 && !page; i++) {
    for (const w of app.windows()) if (!w.isClosed() && !/splash/.test(w.url()) && w.url() !== 'about:blank') page = w
    if (!page) await new Promise((r) => setTimeout(r, 200))
  }
  if (!page) throw new Error('Hauptfenster nicht gefunden')
  await page.setViewportSize({ width: 1300, height: 860 })
  await page.getByText("Los geht's").click({ timeout: 10_000 }).catch(() => {})
    await page.locator('[data-overlay="wizard"]').waitFor({ timeout: 1500 }).then(() => page.keyboard.press('Escape')).then(() => page.locator('[data-overlay="wizard"]').waitFor({ state: 'detached', timeout: 3000 })).catch(() => {})
  await page.waitForSelector('nav [data-nav="dashboard"]', { timeout: 15_000 })
  await page.waitForTimeout(800)
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  page.on('console', (m) => { if (m.type() === 'error') errors.push(`console: ${m.text().slice(0, 300)}`) })
  return { app, page, errors }
}

const where = (page) => page.evaluate(() => { const el = document.querySelector('main [data-page]'); return { page: el?.getAttribute('data-page'), tab: el?.getAttribute('data-tab') ?? undefined, empty: !!document.querySelector('main [data-empty]') } })
async function waitFor(page, want, ms = 4000) {
  const t0 = Date.now()
  let cur = await where(page)
  while ((cur.page !== want.page || (want.tab && cur.tab !== want.tab)) && Date.now() - t0 < ms) { await page.waitForTimeout(100); cur = await where(page) }
  return cur
}

async function run(withServers) {
  const label = withServers ? 'MIT Servern' : 'OHNE Server'
  console.log(`\n== ${label} ==`)
  const { app, page, errors } = await launch(withServers)
  try {
    // 1. Jeder Menüpunkt führt zur richtigen Seite
    for (const n of NAV) {
      await page.locator(`nav [data-nav="${n.id}"]`).click({ timeout: 4000 })
      const cur = await waitFor(page, n)
      ok(cur.page === n.page && (!n.tab || cur.tab === n.tab), `${label}: „${n.id}“ öffnet ${n.page}${n.tab ? '/' + n.tab : ''} (ist: ${cur.page}${cur.tab ? '/' + cur.tab : ''})`)
      const active = await page.locator(`nav [data-nav="${n.id}"]`).getAttribute('aria-current')
      ok(active === 'page', `${label}: „${n.id}“ ist als aktiv markiert`)
      if (!withServers && n.page === 'server') ok(cur.empty, `${label}: „${n.id}“ zeigt einen leeren Zustand statt nichts`)
    }
    // 2. Schnelles Umschalten darf nichts hängen lassen
    for (let round = 0; round < 2; round++) for (const n of NAV) await page.locator(`nav [data-nav="${n.id}"]`).click({ timeout: 4000, delay: 0 }).then(() => page.waitForTimeout(40))
    const last = NAV.at(-1)
    ok((await waitFor(page, last, 3000)).page === last.page, `${label}: nach schnellem Umschalten steht die letzte Seite (Einstellungen)`)
    await page.locator('nav [data-nav="dashboard"]').click()
    ok((await waitFor(page, NAV[0], 3000)).page === 'dashboard', `${label}: danach geht es zurück zum Dashboard`)
    // 3. Nichts verdeckt Menü und Fensterknöpfe
    const covered = await page.evaluate(() => [...document.querySelectorAll('nav button, header button')].filter((b) => { const r = b.getBoundingClientRect(); return !b.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)) }).map((b) => b.getAttribute('data-nav') ?? b.getAttribute('aria-label')))
    ok(covered.length === 0, `${label}: kein Menüpunkt und kein Fensterknopf ist verdeckt${covered.length ? ' (' + covered.join(', ') + ')' : ''}`)
    // 4. Titelleiste zum Verschieben, Knöpfe ohne Drag
    const regions = await page.evaluate(() => ({ header: getComputedStyle(document.querySelector('header')).getPropertyValue('-webkit-app-region'), btn: getComputedStyle(document.querySelector('header button[aria-label]')).getPropertyValue('-webkit-app-region'), nav: getComputedStyle(document.querySelector('nav [data-nav="dashboard"]')).getPropertyValue('-webkit-app-region') }))
    ok(regions.header === 'drag' && regions.btn === 'no-drag' && regions.nav !== 'drag', `${label}: Titelleiste ist Drag-Bereich, Fensterknöpfe und Menü nicht`)
    // 5. Wichtige Knöpfe
    await page.keyboard.press('Control+K')
    // Die Palette wird erst bei Bedarf geladen. Deshalb auf das Erscheinen warten.
    ok(await page.getByRole('dialog').first().waitFor({ timeout: 6000 }).then(() => true).catch(() => false), `${label}: Strg+K öffnet die Befehlspalette`)
    await page.keyboard.press('Escape')
    await page.waitForTimeout(300)
    await page.locator('nav [data-nav="updates"]').click()
    await waitFor(page, { page: 'updates' })
    await page.getByRole('button', { name: /Nach Updates suchen/ }).first().click({ timeout: 3000 })
    ok((await where(page)).page === 'updates', `${label}: „Nach Updates suchen“ lässt sich klicken`)
    await page.locator('nav [data-nav="settings"]').click()
    await waitFor(page, { page: 'settings' })
    await page.getByLabel('Einstellungen durchsuchen').fill('Ruhige')
    const calm = page.getByRole('switch', { name: /Ruhige Darstellung/ })
    await calm.first().click({ timeout: 3000 }).catch(() => page.getByText('Ruhige Darstellung').first().click())
    ok(await page.evaluate(() => document.documentElement.dataset.calm === '1'), `${label}: Schalter „Ruhige Darstellung“ wirkt`)
    await page.getByRole('switch', { name: /Ruhige Darstellung/ }).first().click().catch(() => {})
    if (withServers) {
      await page.locator('nav [data-nav="console"]').click()
      await waitFor(page, { page: 'server', tab: 'console' })
      const find = page.locator('main input').first()
      await find.fill('Fehler')
      ok((await find.inputValue()) === 'Fehler', `${label}: Konsole: Suchfeld nimmt Eingaben an`)
      const cmd = page.locator('main form input').first()
      ok(await cmd.isDisabled(), `${label}: Konsole: Befehlszeile ist bei gestopptem Server gesperrt`)
      await page.locator('nav [data-nav="mods"]').click()
      await waitFor(page, { page: 'server', tab: 'mods' })
      const search = page.locator('main input').first()
      await search.fill('sodium')
      ok((await search.inputValue()) === 'sodium', `${label}: Mod-Suche nimmt Eingaben an`)
      await page.locator('nav [data-nav="players"]').click()
      ok((await waitFor(page, { page: 'server', tab: 'players' })).tab === 'players', `${label}: Spieler-Seite lädt`)
      await page.locator('nav [data-nav="backups"]').click()
      ok((await waitFor(page, { page: 'server', tab: 'backups' })).tab === 'backups', `${label}: Backup-Seite lädt`)
      await page.locator('nav [data-nav="network"]').click()
      ok((await waitFor(page, { page: 'server', tab: 'network' })).tab === 'network', `${label}: Netzwerk-Seite lädt`)
      // Server wechseln
      await page.locator('main select').first().selectOption({ label: 'Test Zwei' })
      await page.waitForTimeout(500)
      ok((await page.locator('main h1').first().innerText()) === 'Test Zwei', `${label}: Serverauswahl wechselt den Server`)
    }
    // 6. Neuer-Server-Dialog lässt sich öffnen und schließen (nichts bleibt als unsichtbares Overlay hängen)
    await page.locator('nav [data-nav="dashboard"]').click()
    await waitFor(page, NAV[0])
    await page.getByRole('button', { name: /Server erstellen/ }).first().click({ timeout: 4000 }).catch(() => page.keyboard.press('Control+N'))
    ok(await page.getByRole('dialog').first().isVisible().catch(() => false), `${label}: „Server erstellen“ öffnet den Assistenten`)
    await page.getByRole('dialog').getByRole('button', { name: /Abbrechen/ }).first().click({ timeout: 3000 })
    await page.waitForTimeout(800)
    ok(!(await page.getByRole('dialog').first().isVisible().catch(() => false)), `${label}: der Assistent schließt sich per Knopf`)
    await page.keyboard.press('Control+N')
    await page.getByRole('dialog').first().waitFor({ timeout: 3000 })
    await page.keyboard.press('Escape')
    await page.waitForTimeout(800)
    ok(!(await page.getByRole('dialog').first().isVisible().catch(() => false)), `${label}: der Assistent schließt sich mit Esc`)
    await page.locator('nav [data-nav="updates"]').click({ timeout: 3000 })
    ok((await waitFor(page, { page: 'updates' }, 3000)).page === 'updates', `${label}: nach dem Schließen des Assistenten ist die Oberfläche wieder bedienbar`)
    // 7. Ruhe: im Leerlauf werden keine Elemente ständig neu aufgebaut (Flacker-Schutz)
    await page.locator('nav [data-nav="dashboard"]').click()
    await waitFor(page, NAV[0])
    await page.waitForTimeout(1500)
    const churn = await page.evaluate(() => new Promise((res) => { let n = 0; const mo = new MutationObserver((l) => { for (const r of l) n += r.removedNodes.length }); mo.observe(document.body, { childList: true, subtree: true }); setTimeout(() => { mo.disconnect(); res(n) }, 4000) }))
    ok(churn <= 6, `${label}: Leerlauf baut kaum Elemente neu auf (${churn} in 4 s)`)
    ok(errors.length === 0, `${label}: keine Skriptfehler (${errors.slice(0, 2).join(' | ')})`)
  } catch (e) {
    // Diagnose: Was war zuletzt zu sehen, und welche Fehler gab es?
    const text = await page.evaluate(() => document.querySelector('main')?.innerText.slice(0, 600)).catch(() => '(nicht lesbar)')
    const inputs = await page.evaluate(() => [...document.querySelectorAll('input')].map((i) => `${i.placeholder || i.type}${i.disabled ? ' (gesperrt)' : ''}`)).catch(() => [])
    console.log(`  DIAGNOSE Seite: ${JSON.stringify(text)}\n  DIAGNOSE Eingabefelder: ${JSON.stringify(inputs)}\n  DIAGNOSE Fehler: ${JSON.stringify(errors.slice(0, 6))}`)
    throw e
  } finally {
    await app.close()
  }
}

try {
  await run(false)
  await run(true)
} catch (e) {
  failures.push(`Abbruch: ${e.message}`)
  console.error(e)
}
console.log(failures.length ? `\n${failures.length} Prüfung(en) fehlgeschlagen:\n- ${failures.join('\n- ')}` : '\nAlle Prüfungen bestanden.')
process.exit(failures.length ? 1 : 0)
