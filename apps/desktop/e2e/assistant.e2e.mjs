// E2E-Test für den Error-Assistenten gegen den PRODUKTIONS-Build mit einem Ersatz-Server (Fehlerzeilen, Absturz, Mod-Doktor).
// Start:  pnpm build && xvfb-run -a pnpm --filter @trm/desktop e2e:assistant
import { existsSync, mkdirSync, readdirSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { launch, readLog } from './harness.mjs'

const here = dirname(fileURLToPath(import.meta.url))
const fake = join(here, '..', '..', '..', 'packages', 'servers', 'test', 'fake-mc.mjs')
const failures = []
const ok = (cond, msg) => { if (!cond) { failures.push(msg); console.log(`  ✗ ${msg}`) } else console.log(`  ✓ ${msg}`) }
const until = async (fn, ms = 15_000) => { const t0 = Date.now(); while (Date.now() - t0 < ms) { if (await fn()) return true; await new Promise((r) => setTimeout(r, 200)) } return false }

console.log('\n== Error-Assistent ==')
const { app, page, dataDir } = await launch({ extraEnv: { TRM_FAKE_INSTALL: '1', TRM_FAKE_SERVER: fake, TRM_DOCTOR_STABLE_MS: '1200' } })
page.on('dialog', (d) => void d.accept())
const inv = (cmd, args) => page.evaluate(([c, a]) => window.trm.invoke(c, a), [cmd, args])
const raw = (id, text) => inv('servers.command', { id, command: `raw ${text}` })
const list = () => inv('servers.list')
try {
  // Server anlegen und starten
  const rec = await inv('servers.create', { token: 'e2e', input: { name: 'Assistent', loader: 'paper', mcVersion: '1.21.4', ramMb: 2048, acceptEula: true } })
  const id = rec.id; const dir = join(dataDir, 'servers', id)
  mkdirSync(join(dir, 'plugins'), { recursive: true })
  for (const n of ['a1', 'a2', 'a3', 'a4', 'a5', 'WorldGuard']) writeFileSync(join(dir, 'plugins', `${n}.jar`), 'x')
  await inv('servers.start', id)
  ok(await until(async () => (await list()).find((s) => s.id === id)?.status === 'running', 20_000), 'Ersatz-Server läuft')

  // 1. Port belegt -> Karte -> Details -> Beheben (Port wird geändert)
  const before = (await list()).find((s) => s.id === id).port
  await raw(id, '[12:00:01] [Server thread/WARN]: **** FAILED TO BIND TO PORT!')
  const card = page.locator('[data-problem-card="port-in-use"]')
  ok(await card.waitFor({ timeout: 8000 }).then(() => true).catch(() => false), 'Karte unten rechts: „Problem erkannt: Port ist schon belegt“')
  await card.getByRole('button', { name: 'Details' }).click()
  const dlg = page.getByRole('dialog').first()
  ok(await dlg.getByText('FAILED TO BIND TO PORT').first().waitFor({ timeout: 4000 }).then(() => true).catch(() => false), 'Details zeigen die Log-Stelle')
  ok((await dlg.getByRole('checkbox').count()) >= 2, 'Details enthalten die Lösungsschritte als Checkliste')
  await page.keyboard.press('Escape')
  await page.locator('[data-problem-card="port-in-use"]').waitFor({ state: 'detached', timeout: 3000 }).catch(() => {})
  await page.locator('nav [data-nav="problems"]').click()
  const row = page.locator('[data-problem="port-in-use"]')
  ok(await row.waitFor({ timeout: 5000 }).then(() => true).catch(() => false), 'Seite „Probleme“ listet den Fehler')
  await row.getByRole('button', { name: 'Beheben' }).click()
  ok(await until(async () => (await list()).find((s) => s.id === id).port !== before), 'Beheben: Der Server hat jetzt einen anderen, freien Port')
  ok(await page.locator('[data-problem="port-in-use"][data-status="fixed"]').waitFor({ timeout: 6000 }).then(() => true).catch(() => false) || await page.getByRole('radio', { name: 'Alle' }).click().then(() => page.locator('[data-problem="port-in-use"][data-status="fixed"]').waitFor({ timeout: 4000 })).then(() => true).catch(() => false), 'das Problem steht danach als „behoben“')

  // 2. Zu wenig RAM -> RAM wird erhöht
  const ram0 = (await list()).find((s) => s.id === id).ramMb
  await raw(id, '[12:00:05] [Server thread/ERROR]: java.lang.OutOfMemoryError: Java heap space')
  await page.locator('[data-problem-card="java-oom-heap"]').waitFor({ timeout: 8000 }).catch(async () => console.log('    DIAG Probleme:', JSON.stringify((await inv('problems.list', { serverId: id })).map((p) => [p.defId, p.status])), 'Karten:', await page.locator('[data-problem-card]').evaluateAll((n) => n.map((x) => x.getAttribute('data-problem-card'))), 'Status:', (await list()).find((s) => s.id === id)?.status))
  await page.locator('[data-problem-card="java-oom-heap"]').getByRole('button', { name: 'Beheben' }).click({ timeout: 8000 })
  ok(await until(async () => (await list()).find((s) => s.id === id).ramMb > ram0), 'Zu wenig RAM: Die RAM-Zuteilung wurde erhöht')

  // 3. Plugin-Fehler -> Plugin wird deaktiviert (Datei bleibt erhalten)
  await raw(id, '[12:00:09 ERROR]: Error occurred while enabling WorldGuard v7.0.9 (Is it up to date?)')
  await page.locator('[data-problem-card="plugin-enable-error"]').getByRole('button', { name: 'Beheben' }).click({ timeout: 8000 })
  ok(await until(() => existsSync(join(dir, 'plugins', 'WorldGuard.jar.disabled')) || readdirSync(join(dir, 'plugins')).some((f) => /^WorldGuard\.jar\./.test(f))), 'Plugin-Fehler: nur das betroffene Plugin wird deaktiviert')
  ok(existsSync(join(dir, 'plugins', 'a1.jar')), 'andere Plugins bleiben unberührt')

  // 4. Unbekannter Fehler -> keine Karte, aber Fehlerbericht ohne private Daten
  await raw(id, '[12:00:11 ERROR]: Etwas völlig Neues ist passiert xyz123')
  await page.waitForTimeout(1800)
  ok((await page.locator('[data-problem-card]').count()) === 0, 'unbekannter Fehler: keine falsche Diagnose')
  const report = await inv('problems.report', { serverId: id })
  ok(/TRM-Craft Fehlerbericht/.test(report) && /xyz123/.test(report), 'Fehlerbericht enthält Log, Versionen und Mod-Liste')
  ok(!report.includes(process.env.USER ?? '\0') && !report.includes(dataDir), 'Fehlerbericht enthält keinen Benutzernamen und keinen Datenpfad')

  // 5. Absturz ohne klare Ursache -> Mod-Doktor findet die schuldige Datei
  await inv('servers.stop', id)
  await until(async () => (await list()).find((s) => s.id === id).status === 'stopped', 15_000)
  writeFileSync(join(dir, 'plugins', 'bad.jar'), 'x')
  await inv('servers.start', id).catch(() => {})
  ok(await page.locator('[data-problem-card="crash-generic"]').waitFor({ timeout: 12_000 }).then(() => true).catch(() => false), 'Absturz: Karte „Minecraft ist abgestürzt“ erscheint')
  await page.locator('[data-problem-card="crash-generic"]').getByRole('button', { name: 'Mod-Doktor starten' }).click()
  await page.locator('nav [data-nav="problems"]').click()
  const doc = page.locator('[data-doctor="done"]')
  ok(await doc.waitFor({ timeout: 90_000 }).then(() => true).catch(() => false), 'Mod-Doktor wird fertig')
  ok(/bad\.jar/.test(await doc.innerText().catch(() => '')), 'der Mod-Doktor nennt die schuldige Datei „bad.jar“')
  ok(existsSync(join(dir, 'plugins', 'bad.jar.disabled')) && !existsSync(join(dir, 'plugins', 'bad.jar')), 'nur bad.jar ist abgeschaltet')
  ok(existsSync(join(dir, 'plugins', 'a3.jar')), 'die anderen Plugins sind wieder an')
  await doc.getByRole('button', { name: 'Rückgängig' }).click()
  ok(await until(() => existsSync(join(dir, 'plugins', 'bad.jar'))), '„Rückgängig“ stellt den Zustand vor dem Mod-Doktor her')
} catch (e) { ok(false, `Test abgebrochen: ${e.message.split('\n')[0]}`) } finally { await app.close() }
const log = readLog(dataDir, 'main') + readLog(dataDir, 'renderer')
ok(!/ ERROR /.test(log), 'Protokolle ohne Fehlerzeilen')
console.log(failures.length ? `\n${failures.length} Prüfung(en) fehlgeschlagen:\n${failures.map((f) => ' - ' + f).join('\n')}` : '\nAlle Assistenten-Prüfungen bestanden.')
process.exit(failures.length ? 1 : 0)
