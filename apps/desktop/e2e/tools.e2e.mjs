// E2E: Diagnose, Speicher-Aufräumer, Sicherheitscheck und Gesundheitsampel gegen den PRODUKTIONS-Build.
// Start:  pnpm build && xvfb-run -a pnpm --filter @trm/desktop e2e:tools
import { createRequire } from 'node:module'
import { createWriteStream, existsSync, mkdirSync, utimesSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { launch, readLog } from './harness.mjs'

const require = createRequire(import.meta.url)
const archiver = require('archiver')
const here = dirname(fileURLToPath(import.meta.url))
const fake = join(here, '..', '..', '..', 'packages', 'servers', 'test', 'fake-mc.mjs')
const failures = []
const ok = (cond, msg) => { if (!cond) { failures.push(msg); console.log(`  ✗ ${msg}`) } else console.log(`  ✓ ${msg}`) }
const until = async (fn, ms = 15_000) => { const t0 = Date.now(); while (Date.now() - t0 < ms) { if (await fn()) return true; await new Promise((r) => setTimeout(r, 200)) } return false }
const cls = (...s) => Buffer.from(`\xCA\xFE\xBA\xBE${s.map((x) => `\x01${x}\x00`).join('')}`, 'latin1')
const jar = (p, files) => new Promise((res, rej) => { mkdirSync(dirname(p), { recursive: true }); const o = createWriteStream(p); const z = archiver('zip'); o.on('close', res); z.on('error', rej); z.pipe(o); for (const [n, c] of Object.entries(files)) z.append(c, { name: n }); void z.finalize() })
const age = (p, days) => { const t = (Date.now() - days * 86_400_000) / 1000; utimesSync(p, t, t) }

const { app, page, dataDir } = await launch({ extraEnv: { TRM_FAKE_INSTALL: '1', TRM_FAKE_SERVER: fake } })
page.on('dialog', (d) => void d.accept())
const inv = (cmd, args) => page.evaluate(([c, a]) => window.trm.invoke(c, a), [cmd, args])
try {
  const rec = await inv('servers.create', { token: 'e2e', input: { name: 'Werkzeug', loader: 'paper', mcVersion: '1.21.4', ramMb: 2048, acceptEula: true } })
  const id = rec.id; const dir = join(dataDir, 'servers', id)

  console.log('\n== Diagnose ==')
  await page.locator('nav [data-nav="diagnose"]').click()
  ok(await page.locator('[data-check="disk"]').waitFor({ timeout: 20_000 }).then(() => true).catch(() => false), 'die Diagnose zeigt ihre Prüfungen (Speicherplatz, RAM, Java, Ports …)')
  const checks = await page.locator('[data-check]').evaluateAll((n) => n.map((x) => `${x.getAttribute('data-check')}:${x.getAttribute('data-status')}`))
  ok(['ram', 'data', 'internet', 'sftp', 'playit'].every((k) => checks.some((c) => c.startsWith(k + ':'))), `alle Bereiche sind dabei (${checks.length} Haken)`)
  ok(checks.some((c) => c.endsWith(':ok')), 'es gibt grüne Haken')

  console.log('\n== Speicher-Aufräumer ==')
  for (let i = 0; i < 5; i++) { const p = join(dataDir, 'backups', id, `backup-${i}.zip`); mkdirSync(dirname(p), { recursive: true }); writeFileSync(p, 'x'.repeat(2000)); age(p, i) }
  const oldLog = join(dir, 'logs', '2020-01-01-1.log.gz'); mkdirSync(dirname(oldLog), { recursive: true }); writeFileSync(oldLog, 'l'.repeat(800)); age(oldLog, 90)
  mkdirSync(join(dir, 'world'), { recursive: true }); writeFileSync(join(dir, 'world', 'level.dat'), 'welt')
  await inv('servers.update', { id, patch: { backup: { keep: 2 } } })
  await page.locator('nav [data-nav="diagnose"]').click()
  await page.getByRole('button', { name: 'Speicher' }).click()
  ok(await page.locator('[data-storage="chart"]').waitFor({ timeout: 15_000 }).then(() => true).catch(() => false), 'Diagramm zeigt, wofür der Speicher belegt ist')
  ok((await page.locator('[data-clean="old-backup"]').count()) === 3, 'drei alte Backups über der Regel (2 behalten) werden vorgeschlagen')
  ok(/Du sparst/.test(await page.locator('[data-storage="saving"]').innerText()), '„Du sparst …“ wird angezeigt')
  await page.getByRole('checkbox', { name: /backup-4\.zip/ }).uncheck()
  await page.getByRole('button', { name: 'Aufräumen' }).click()
  ok(await until(() => !existsSync(join(dataDir, 'backups', id, 'backup-3.zip')) && !existsSync(oldLog)), 'ausgewählte Dinge sind aufgeräumt')
  ok(existsSync(join(dataDir, 'backups', id, 'backup-4.zip')), 'ein abgewähltes Backup bleibt')
  ok(existsSync(join(dataDir, 'backups', id, 'backup-0.zip')) && existsSync(join(dir, 'world', 'level.dat')), 'das neueste Backup und die Welt bleiben immer')
  ok(await page.locator('[data-trash]').first().waitFor({ timeout: 8000 }).then(() => true).catch(() => false), 'Aufgeräumtes liegt im Papierkorb')
  await page.locator('[data-trash]').first().getByRole('button', { name: 'Wiederherstellen' }).click()
  ok(await until(() => existsSync(join(dataDir, 'backups', id, 'backup-2.zip')) || existsSync(join(dataDir, 'backups', id, 'backup-3.zip')) || existsSync(oldLog)), 'aus dem Papierkorb lässt sich etwas wiederherstellen')

  console.log('\n== Sicherheitscheck ==')
  await jar(join(dir, 'plugins', 'boese.jar'), { 'M.class': cls('Microsoft Edge\\libWebGL64.jar', '85.217.144.130'), 'plugin.yml': Buffer.from('name: boese') })
  await jar(join(dir, 'plugins', 'harmlos.jar'), { 'H.class': cls('org/bukkit/plugin/java/JavaPlugin', 'hallo'), 'plugin.yml': Buffer.from('name: harmlos') })
  await page.locator('nav [data-nav="security"]').click()
  await page.getByRole('button', { name: 'Alle prüfen' }).click()
  ok(await page.locator('[data-verdict="red"][data-quarantined="1"]').waitFor({ timeout: 25_000 }).then(() => true).catch(() => false), 'die präparierte Testdatei wird als verdächtig erkannt und in die Quarantäne gelegt')
  ok(!existsSync(join(dir, 'plugins', 'boese.jar')) && existsSync(join(dir, '.trm', 'quarantine', 'boese.jar')), 'sie wird nicht mehr geladen (liegt nicht mehr im Plugin-Ordner)')
  ok((await page.locator('[data-verdict="yellow"]').count()) >= 1 && existsSync(join(dir, 'plugins', 'harmlos.jar')), 'eine harmlose Datei unbekannter Herkunft bleibt, mit gelber Ampel')
  ok(await page.locator('[data-security="hint"]').innerText().then((t) => /keine Garantie/.test(t)), 'klarer Hinweis: eine Hilfe, keine Garantie')
  await page.locator('[data-verdict="red"]').getByRole('button', { name: 'Freigeben' }).click()
  ok(await until(() => existsSync(join(dir, 'plugins', 'boese.jar'))), 'ausdrücklich freigegeben: die Datei geht zurück in den Ordner')
  await page.getByRole('button', { name: 'Alle prüfen' }).click(); await page.waitForTimeout(2500)
  ok(existsSync(join(dir, 'plugins', 'boese.jar')), 'freigegebene Dateien werden nicht erneut weggesperrt')

  console.log('\n== Gesundheitsampel ==')
  await page.locator('nav [data-nav="dashboard"]').click()
  const badge = page.locator('[data-health]').first()
  ok(await badge.waitFor({ timeout: 25_000 }).then(() => true).catch(() => false), 'auf der Serverkarte erscheint die Gesundheitsampel')
  await badge.getByRole('button', { name: /Warum/ }).click()
  ok((await page.getByRole('dialog', { name: 'Gründe' }).locator('li').count()) >= 1, '„Warum?“ nennt die Gründe')
} catch (e) { ok(false, `Test abgebrochen: ${e.message.split('\n')[0]}`) } finally { await app.close() }
const log = readLog(dataDir, 'main') + readLog(dataDir, 'renderer')
ok(!/ ERROR /.test(log), 'Protokolle ohne Fehlerzeilen')
console.log(failures.length ? `\n${failures.length} Prüfung(en) fehlgeschlagen:\n${failures.map((f) => ' - ' + f).join('\n')}` : '\nAlle Werkzeug-Prüfungen bestanden.')
process.exit(failures.length ? 1 : 0)
