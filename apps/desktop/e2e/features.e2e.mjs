// E2E: Zeitmaschine, Spielerprofil, Leistungs-Assistent, Befehle in normaler Sprache, Absturzmelder, Dashboard-Karte.
// Start:  pnpm build && xvfb-run -a pnpm --filter @trm/desktop e2e:features
import { writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { launch, readLog } from './harness.mjs'

const here = dirname(fileURLToPath(import.meta.url))
const fake = join(here, '..', '..', '..', 'packages', 'servers', 'test', 'fake-mc.mjs')
const failures = []
const ok = (cond, msg) => { if (!cond) { failures.push(msg); console.log(`  ✗ ${msg}`) } else console.log(`  ✓ ${msg}`) }
const until = async (fn, ms = 15_000) => { const t0 = Date.now(); while (Date.now() - t0 < ms) { if (await fn()) return true; await new Promise((r) => setTimeout(r, 150)) } return false }

console.log('\n== Zeitmaschine, Profile, Assistenten ==')
const { app, page, dataDir } = await launch({ extraEnv: { TRM_FAKE_INSTALL: '1', TRM_FAKE_SERVER: fake } })
const inv = (cmd, args) => page.evaluate(([c, a]) => window.trm.invoke(c, a), [cmd, args])
const view = async (id) => (await inv('servers.list')).find((s) => s.id === id)
const openServerTab = async (name, k) => { await page.locator('nav [data-nav="dashboard"]').click(); await page.getByText(name).first().click(); await page.waitForTimeout(250); await page.locator('main [role=radiogroup]').first().locator('[role=radio]').nth(k).click() }
try {
  const rec = await inv('servers.create', { token: 'e2e', input: { name: 'Feature', loader: 'paper', mcVersion: '1.21.4', ramMb: 2048, acceptEula: true } })
  const id = rec.id

  // ---- Zeitmaschine ----
  await inv('backups.create', { id }); await new Promise((r) => setTimeout(r, 1100)); await inv('backups.create', { id, label: 'mein-test' })
  await page.locator('nav [data-nav="backups"]').click().catch(() => {})
  await page.locator('nav [data-nav="dashboard"]').click(); await page.getByText('Feature').first().click(); await page.waitForTimeout(250)
  await page.locator('nav [data-nav="backups"]').click()
  ok(await page.locator('[data-timemachine]').waitFor({ timeout: 8000 }).then(() => true).catch(() => false), 'Zeitleiste erscheint im Backup-Tab')
  ok((await page.locator('[data-backup]').count()) === 2, 'beide Sicherungen stehen in der Zeitleiste')
  ok(/heute/i.test(await page.locator('[data-timemachine]').innerText()), 'Tagesüberschrift „Heute“')
  await page.locator('[data-backup] [data-travel]').last().click()
  ok(await page.locator('[data-travel-dialog]').waitFor({ timeout: 4000 }).then(() => true).catch(() => false), 'Zurückreisen fragt nach (eigener Dialog)')
  ok(/automatisch eine Sicherung/.test(await page.locator('[data-travel-dialog]').innerText()), 'Dialog erklärt die automatische Sicherheits-Sicherung')
  await page.keyboard.press('Escape')
  ok(await page.locator('[data-travel-dialog]').waitFor({ state: 'detached', timeout: 2000 }).then(() => true).catch(() => false), 'Esc schließt den Dialog')
  await page.locator('[data-backup] [data-travel]').last().click()
  await page.locator('[data-travel-confirm]').click()
  ok(await until(async () => (await page.locator('[data-backup]').count()) === 3, 15_000), 'nach dem Zurückreisen gibt es die Sicherheits-Sicherung')
  ok(/Sicherheits-Sicherung/.test(await page.locator('[data-timemachine]').innerText()), 'Sicherheits-Sicherung ist gekennzeichnet')

  // ---- Server starten, Spieler, Profil ----
  await inv('servers.start', id)
  ok(await until(async () => (await view(id))?.status === 'running', 25_000), 'Server läuft')
  await inv('servers.command', { id, command: 'join Alice' }); await new Promise((r) => setTimeout(r, 1500))
  await inv('servers.command', { id, command: 'leave Alice' }); await new Promise((r) => setTimeout(r, 800))
  await inv('servers.command', { id, command: 'join Alice' })
  ok(await until(async () => (await inv('players.profile', { id, name: 'Alice' }))?.entry.sessions >= 2, 8000), 'Profil-Befehl liefert Sitzungen')
  await openServerTab('Feature', 1)
  await page.locator('[data-open-profile="Alice"]').click({ timeout: 8000 })
  ok(await page.locator('[data-player-profile]').waitFor({ timeout: 4000 }).then(() => true).catch(() => false), 'Spielerprofil öffnet sich')
  const txt = await page.locator('[data-player-profile]').innerText()
  ok(/Spielzeit gesamt/.test(txt) && /Sitzungen/.test(txt) && /Ø Sitzung/.test(txt), 'Profil zeigt Spielzeit, Sitzungen und Durchschnitt')
  ok((await page.locator('[data-bars]').count()) === 2, 'Diagramme nach Uhrzeit und Wochentag')
  await page.keyboard.press('Escape')
  ok(await page.locator('[data-player-profile]').waitFor({ state: 'detached', timeout: 2000 }).then(() => true).catch(() => false), 'Esc schließt das Profil')

  // ---- Dashboard-Karte ----
  await page.locator('nav [data-nav="dashboard"]').click()
  ok(await page.locator('[data-dashboard-map] [data-livemap]').waitFor({ timeout: 8000 }).then(() => true).catch(() => false), 'Live-Karte auf dem Dashboard')

  // ---- Leistungs-Assistent ----
  await openServerTab('Feature', 6)
  ok(await page.locator('[data-perf-advisor]').waitFor({ timeout: 6000 }).then(() => true).catch(() => false), 'Leistungs-Assistent im Leistungs-Tab')
  ok(await page.locator('[data-advice]').count() >= 1, 'zeigt mindestens eine Aussage (zu wenig Messwerte oder Empfehlung)')

  // ---- Befehle in normaler Sprache ----
  await page.locator('nav [data-nav="dashboard"]').click()
  await page.keyboard.press('Control+k')
  await page.locator('[role=dialog] input').fill('stoppe feature')
  ok(await page.locator('[role=option]').first().innerText().then((t) => /Feature.*stoppen/.test(t)).catch(() => false), 'Palette versteht „stoppe feature“')
  await page.keyboard.press('Enter')
  ok(await until(async () => (await view(id))?.status === 'stopped', 25_000), 'der Befehl wurde ausgeführt (Server gestoppt)')

  // ---- Eingabedialog statt window.prompt (gibt es in Electron nicht): Ordner anlegen, umbenennen, Server klonen ----
  await openServerTab('Feature', 2)
  await page.getByRole('button', { name: 'Neuer Ordner' }).click()
  ok(await page.locator('[data-ask-dialog]').waitFor({ timeout: 4000 }).then(() => true).catch(() => false), '„Neuer Ordner“ öffnet den Eingabedialog')
  await page.locator('[data-ask-dialog] input').fill('testordner'); await page.locator('[data-ask-confirm]').click()
  ok(await page.getByText('testordner').first().waitFor({ timeout: 6000 }).then(() => true).catch(() => false), 'Ordner wurde angelegt')
  await page.getByRole('button', { name: 'Umbenennen' }).first().click()
  await page.locator('[data-ask-dialog] input').fill('umbenannt'); await page.keyboard.press('Enter')
  ok(await page.getByText('umbenannt').first().waitFor({ timeout: 6000 }).then(() => true).catch(() => false), 'Umbenennen mit Enter funktioniert')
  await page.getByRole('button', { name: 'Neuer Ordner' }).click(); await page.keyboard.press('Escape')
  ok(await page.locator('[data-ask-dialog]').waitFor({ state: 'detached', timeout: 2000 }).then(() => true).catch(() => false), 'Esc bricht den Eingabedialog ab')
  await openServerTab('Feature', 9)
  await page.getByRole('button', { name: 'Server klonen' }).click()
  await page.locator('[data-ask-dialog] input').fill('Feature Kopie'); await page.locator('[data-ask-confirm]').click()
  ok(await until(async () => (await inv('servers.list')).some((x) => x.name === 'Feature Kopie'), 15_000), 'Server klonen über den Dialog')

  // ---- Absturzmelder ----
  writeFileSync(join(dataDir, 'crash-pending.json'), JSON.stringify({ when: new Date().toISOString(), version: '0.0.0', platform: 'test', kind: 'Hauptprozess', text: 'Error: Test\n  at C:\\Users\\max\\x.js' }))
  await page.reload()
  ok(await page.locator('[data-crash-dialog]').waitFor({ timeout: 12_000 }).then(() => true).catch(() => false), 'Absturzmelder zeigt den Bericht beim nächsten Start')
  await page.getByRole('button', { name: 'Verstanden' }).click()
  ok((await inv('app.crash.get')) === null, 'Bericht ist danach weg')

  // ---- Kleiner Bildschirm: Seitenleiste darf unten nichts abschneiden ----
  for (const [w, h] of [[1280, 600], [1000, 600], [1280, 720]]) {
    await page.setViewportSize({ width: w, height: h }); await page.waitForTimeout(250)
    const g = await page.evaluate(() => {
      const nav = document.querySelector('nav[aria-label=Navigation]'); const set = document.querySelector('nav [data-nav="settings"]').getBoundingClientRect()
      const sc = document.querySelector('[data-nav-scroll]')
      return { navBottom: nav.getBoundingClientRect().bottom, setBottom: set.bottom, setTop: set.top, winH: innerHeight, scrolls: sc.scrollHeight > sc.clientHeight, usageShown: !!document.querySelector('.side-usage') && getComputedStyle(document.querySelector('.side-usage')).display !== 'none' }
    })
    ok(g.setBottom <= g.winH + 0.5 && g.setTop >= 0, `${w}×${h}: „Einstellungen“ ist vollständig sichtbar`)
    ok(g.navBottom <= g.winH + 0.5, `${w}×${h}: Seitenleiste ragt nicht über das Fenster`)
    if (h <= 820) ok(!g.usageShown, `${w}×${h}: PC-Auslastung weicht dem Platzmangel`)
    // Jeder Eintrag ist erreichbar (scrollen), auch der letzte der Liste.
    await page.locator('nav [data-nav="updates"]').scrollIntoViewIfNeeded(); await page.locator('nav [data-nav="updates"]').click()
    ok(await page.locator('[data-page="updates"]').waitFor({ timeout: 4000 }).then(() => true).catch(() => false), `${w}×${h}: letzter Eintrag „Updates“ lässt sich erreichen`)
  }
  await page.setViewportSize({ width: 1300, height: 860 })

  const errs = readLog(dataDir, 'main').split('\n').filter((l) => /\bERROR\b/.test(l) && !/Unbehandelt/.test(l))
  ok(errs.length === 0, `Protokolle ohne Fehlerzeilen${errs.length ? ': ' + errs[0] : ''}`)
} catch (e) { failures.push(`Test abgebrochen: ${e.message}`); console.log(`  ✗ Test abgebrochen: ${e.stack?.split('\n').slice(0, 3).join(' | ')}`) }
await app.close().catch(() => {})
if (failures.length) { console.log(`\n${failures.length} Prüfung(en) fehlgeschlagen.`); process.exit(1) }
console.log('\nAlle Feature-Prüfungen bestanden.')
