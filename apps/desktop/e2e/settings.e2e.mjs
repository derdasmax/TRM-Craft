// E2E: neue Einstellungen (Bereiche, Suche mit Synonymen, Einfach/Experte, Rückgängig, Export/Import, Zurücksetzen) und Benchmark.
// Start:  pnpm build && xvfb-run -a pnpm --filter @trm/desktop e2e:settings
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { launch, readLog } from './harness.mjs'

const failures = []
const ok = (cond, msg) => { if (!cond) { failures.push(msg); console.log(`  ✗ ${msg}`) } else console.log(`  ✓ ${msg}`) }
const { app, page, dataDir } = await launch({ servers: 1, extraEnv: { TRM_BENCH_FAST: '1' } })
page.on('dialog', (d) => void d.accept())
const inv = (cmd, args) => page.evaluate(([c, a]) => window.trm.invoke(c, a), [cmd, args])
const has = (sel) => page.locator(sel).first().waitFor({ timeout: 4000 }).then(() => true).catch(() => false)
try {
  await page.locator('nav [data-nav="settings"]').click()
  await page.locator('[data-settings]').waitFor({ timeout: 8000 })
  const sections = await page.locator('[data-section]').evaluateAll((n) => n.map((x) => x.getAttribute('data-section')))
  ok(sections.length === 13, `13 Bereiche in der linken Navigation (${sections.length})`)
  for (const id of ['allgemein', 'darstellung', 'java', 'netzwerk', 'backups', 'sicherheit', 'leistung', 'updates', 'meldungen', 'assistent', 'erweitert', 'ueber']) {
    await page.locator(`[data-section="${id}"]`).click()
    ok(await has('[data-setting], [data-sftp="section"]'), `Bereich „${id}“ zeigt Inhalt`)
  }

  // Einfach / Experte
  await page.locator('[data-section="allgemein"]').click()
  const simple = await page.locator('[data-setting]').count()
  await page.getByRole('radio', { name: 'Experte' }).click()
  ok((await page.locator('[data-setting]').count()) > simple, 'Experte zeigt mehr Optionen als Einfach')
  await page.getByRole('radio', { name: 'Einfach' }).click()

  // Suche mit Synonymen und Hervorhebung
  const search = page.getByLabel('Einstellungen durchsuchen')
  await search.fill('RAM')
  ok(await has('[data-setting="bench"], [data-setting="java"]') || (await page.locator('[data-setting]').count()) > 0, '„RAM“ findet verwandte Einstellungen (Arbeitsspeicher)')
  await search.fill('akku')
  ok(await has('[data-setting="laptop"]'), '„Akku“ findet den Laptop-Modus')
  await search.fill('Ruhige')
  ok(await has('[data-setting="calm"] mark'), 'Treffer werden hervorgehoben')
  await search.fill('xqzwv')
  ok(await has('[data-empty="settings"]'), 'ohne Treffer gibt es einen freundlichen Hinweis')
  await search.fill('')

  // Sofort speichern, Rückgängig, Verlauf
  await page.locator('[data-section="darstellung"]').click()
  await page.getByRole('radio', { name: 'Hell' }).click()
  ok(await has('[data-saved]'), '„Gespeichert“ erscheint ohne Speichern-Knopf')
  ok((await page.evaluate(() => document.documentElement.dataset.theme)) === 'light', 'Live-Vorschau: Das Design wechselt sofort')
  await page.getByRole('button', { name: 'Rückgängig' }).click()
  ok(await page.waitForFunction(() => document.documentElement.dataset.theme === 'dark', null, { timeout: 4000 }).then(() => true).catch(() => false), '„Rückgängig“ stellt den alten Wert her')
  ok(await has('[data-history]'), 'der Änderungsverlauf ist da')
  await page.getByRole('radio', { name: 'Violett' }).or(page.locator('[data-accent="violet"]')).first().click()
  ok((await page.evaluate(() => document.documentElement.dataset.accent)) === 'violet', 'Akzentfarbe wirkt sofort')

  // Pro Bereich zurücksetzen
  await page.getByRole('button', { name: 'Auf Standard zurücksetzen' }).click()
  ok(await page.waitForFunction(() => document.documentElement.dataset.accent === 'emerald', null, { timeout: 5000 }).then(() => true).catch(() => false), 'Auf Standard zurücksetzen gilt für den Bereich')

  // Export / Import
  await inv('settings.update', { accent: 'sky', ui: { expert: true } })
  const file = join(dataDir, 'export.json')
  await inv('settings.export', file)
  const exported = JSON.parse(readFileSync(file, 'utf8'))
  ok(exported.trmcraft === 1 && exported.settings.accent === 'sky', 'Export schreibt die Einstellungen in eine Datei')
  const allKeys = JSON.stringify(exported); ok(!/"(password|token|secret|apiKey|passwordHash)"/i.test(allKeys) && exported.settings.remote.tlsKeyPath === '' && exported.settings.remote.deviceName === '', 'der Export enthält keine Passwörter, Schlüssel oder Gerätedaten')
  await inv('settings.update', { accent: 'rose' })
  const back = await inv('settings.import', file)
  ok(back.accent === 'sky', 'Import übernimmt die Datei')
  await inv('settings.update', { ui: { expert: false } })

  // Benchmark
  await page.locator('[data-section="leistung"]').click()
  await page.getByRole('button', { name: 'Benchmark starten' }).click()
  ok(await has('[data-bench="done"] [data-bench-result]') || await page.locator('[data-bench-result]').first().waitFor({ timeout: 60_000 }).then(() => true).catch(() => false), 'Der Benchmark läuft durch und zeigt ein Ergebnis')
  const text = await page.locator('[data-bench-result]').innerText()
  ok(/Spieler auf Vanilla\/Paper/.test(text) && /Empfohlener RAM/.test(text), 'Das Ergebnis ist verständlich (Spielerzahl, RAM-Empfehlung)')
  ok(existsSync(join(dataDir, 'benchmarks.json')), 'das Ergebnis wird gespeichert')
  await page.getByRole('button', { name: 'Benchmark starten' }).click()
  ok(await page.waitForFunction(() => document.querySelectorAll('[data-bench-score]').length > 0 && /vorher/.test(document.querySelector('[data-bench-score]').textContent), null, { timeout: 60_000 }).then(() => true).catch(() => false), 'der Verlauf vergleicht mit der früheren Messung')
  await inv('servers.start', (await inv('servers.list'))[0].id).catch(() => {})
  await page.waitForTimeout(500)
} catch (e) { ok(false, `Test abgebrochen: ${e.message.split('\n')[0]}`) } finally { await app.close() }
const log = readLog(dataDir, 'main') + readLog(dataDir, 'renderer')
ok(!/ ERROR /.test(log), 'Protokolle ohne Fehlerzeilen')
console.log(failures.length ? `\n${failures.length} Prüfung(en) fehlgeschlagen:\n${failures.map((f) => ' - ' + f).join('\n')}` : '\nAlle Einstellungs-Prüfungen bestanden.')
process.exit(failures.length ? 1 : 0)
