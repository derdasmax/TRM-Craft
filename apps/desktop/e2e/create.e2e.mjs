// E2E-Test „Server erstellen“ gegen den PRODUKTIONS-Build (ohne Internet: Downloads, Java und Versionslisten sind Attrappen).
// Erstellt 10 Server hintereinander über den Assistenten (Vanilla, Paper, Folia, Velocity im Wechsel). Nie darf der Bildschirm dunkel bleiben.
// Start:  pnpm build && xvfb-run -a pnpm --filter @trm/desktop e2e:create
import { launch, readLog, visibleContent, waitVisible } from './harness.mjs'

const failures = []
const ok = (cond, msg) => { if (!cond) { failures.push(msg); console.log(`  ✗ ${msg}`) } else console.log(`  ✓ ${msg}`) }
const LOADERS = ['Vanilla', 'Paper', 'Folia']
// Ein Proxy (Velocity) nutzt zunächst fest Port 25577: Es gibt ihn deshalb nur einmal (Server 4). Danach ist die Meldung dafür ein eigener Test.
const loaderFor = (i) => (i === 3 ? 'Velocity' : LOADERS[i % LOADERS.length])

/** Prüft, dass nichts Vollflächiges über der App liegt: Die Mitte des Fensters gehört zur Seite, nicht zu einem Overlay. */
const covered = (page) => page.evaluate(() => {
  const el = document.elementFromPoint(innerWidth / 2, innerHeight / 2)
  const overlay = el?.closest('[data-overlay], [role="dialog"]')
  const fixedFull = [...document.querySelectorAll('body *')].filter((n) => { const cs = getComputedStyle(n); const r = n.getBoundingClientRect(); return cs.position === 'fixed' && r.width >= innerWidth - 2 && r.height >= innerHeight - 2 && cs.display !== 'none' && Number(cs.opacity) > 0.05 && !n.hasAttribute('data-expected') })
  return { overlay: !!overlay, fixedFull: fixedFull.length }
})

async function wizardCreate(page, loader, name) {
  await page.keyboard.press('Control+N')
  const dlg = page.getByRole('dialog').first()
  await dlg.waitFor({ timeout: 6000 })
  await dlg.getByRole('radio', { name: new RegExp(`^${loader}`) }).first().click()
  const next = dlg.getByRole('button', { name: 'Weiter' })
  const create = dlg.getByRole('button', { name: /^Server erstellen$/ })
  for (let i = 0; i < 6; i++) {
    await page.waitForTimeout(400) // Übergang zwischen den Schritten abwarten
    if (await create.isVisible().catch(() => false)) break
    const nameInput = dlg.getByLabel('Servername')
    if (await nameInput.isVisible().catch(() => false)) await nameInput.fill(name)
    await next.click({ timeout: 8000 })
  }
  await page.waitForTimeout(400)
  const eula = dlg.getByRole('checkbox')
  if (await eula.count()) await eula.first().click()
  await create.click({ timeout: 5000 })
  return dlg
}

console.log('\n== 10 Server nacheinander erstellen ==')
{
  const { app, page, dataDir, errors } = await launch({ extraEnv: { TRM_FAKE_INSTALL: '1' } })
  try {
    let sawSteps = false
    for (let i = 0; i < 10; i++) {
      const name = `Test ${i + 1} ${loaderFor(i)}`
      const dlg = await wizardCreate(page, loaderFor(i), name)
      sawSteps = (await page.locator('[data-create-step]').first().waitFor({ timeout: 3000 }).then(() => true).catch(() => false)) || sawSteps
      // Der Assistent verschwindet, die neue Serverseite erscheint
      const closed = await page.locator('[data-overlay="wizard"]').waitFor({ state: 'detached', timeout: 15_000 }).then(() => true).catch(() => false)
      if (!closed) console.log('    Assistent offen, Inhalt:', (await dlg.innerText().catch(() => '(weg)')).replace(/\s+/g, ' ').slice(-300))
      const h1 = await page.locator('main h1').first().innerText({ timeout: 6000 }).catch(() => '')
      const vis = await waitVisible(page, 3000)
      const cov = await covered(page)
      const clickable = await page.locator('nav [data-nav="dashboard"]').click({ timeout: 3000 }).then(() => true).catch(() => false)
      const good = closed && h1 === name && vis.ok && !cov.overlay && cov.fixedFull === 0 && clickable
      ok(good, `Server ${i + 1} (${loaderFor(i)}): Assistent weg, Serverseite „${h1}“ sichtbar, nichts verdeckt, Menü klickbar${good ? '' : ` [closed=${closed} sichtbar=${vis.ok}${vis.ok ? '' : ' ' + vis.why} overlay=${cov.overlay} fest=${cov.fixedFull} klickbar=${clickable}]`}`)
      if (i < 9) await page.waitForTimeout(150)
    }
    ok(sawSteps, 'beim Erstellen werden die Schritte (Ordner, Java, Software, Loader, Fertig) angezeigt')
    await page.locator('nav [data-nav="dashboard"]').click()
    const cards = await page.locator('main').getByText(/^Test \d+ /).count()
    ok(cards >= 10, `alle 10 Server stehen im Dashboard (${cards})`)
    ok(errors.filter((e) => !/Failed to load resource|ERR_/.test(e)).length === 0, `keine Konsolenfehler${errors.length ? ': ' + errors.slice(0, 2).join(' | ') : ''}`)
  } catch (e) { ok(false, `Test abgebrochen: ${e.message.split('\n')[0]}`) } finally { await app.close() }
  const log = readLog(dataDir, 'main') + readLog(dataDir, 'renderer')
  ok(!/ ERROR /.test(log) && !/Renderer-Prozess beendet/.test(log), 'Protokolle ohne Fehler und ohne Absturz des Anzeigeprozesses')
}

console.log('\n== Zweiter Proxy auf demselben Port ==')
{
  const { app, page } = await launch({ extraEnv: { TRM_FAKE_INSTALL: '1' } })
  try {
    for (const [n, expectOk] of [['Proxy A', true], ['Proxy B', false]]) {
      const dlg = await wizardCreate(page, 'Velocity', n)
      if (expectOk) { ok(await page.locator('[data-overlay="wizard"]').waitFor({ state: 'detached', timeout: 15_000 }).then(() => true).catch(() => false), 'erster Proxy wird erstellt') }
      else {
        const al = dlg.locator('[data-state="error"]')
        ok(await al.waitFor({ timeout: 10_000 }).then(() => true).catch(() => false), 'zweiter Proxy: verständliche Meldung')
        const t = await al.innerText()
        ok(/Proxy A/.test(t) && !/Error invoking remote method/.test(t), 'die Meldung nennt den Server mit dem belegten Port, ohne technischen Vorspann')
        await page.keyboard.press('Escape')
      }
    }
  } catch (e) { ok(false, `Test abgebrochen: ${e.message.split('\n')[0]}`) } finally { await app.close() }
}

console.log('\n== Erstellen schlägt fehl ==')
{
  const { app, page, dataDir } = await launch({ extraEnv: { TRM_FAKE_INSTALL: '1', TRM_SIMULATE: 'servers.create=fail' } })
  try {
    const dlg = await wizardCreate(page, 'Paper', 'Fehlerfall')
    const alert = dlg.locator('[data-state="error"]')
    ok(await alert.waitFor({ timeout: 8000 }).then(() => true).catch(() => false), 'verständliche Fehlermeldung statt schwarzem Bildschirm')
    ok(/Es wurde nichts angelegt/.test(await alert.innerText()), 'die Meldung sagt, dass nichts angelegt wurde')
    ok(await dlg.getByRole('button', { name: /^Server erstellen$/ }).isEnabled(), 'Erneut versuchen ist möglich')
    await page.keyboard.press('Escape')
    ok(await page.locator('[data-overlay="wizard"]').waitFor({ state: 'detached', timeout: 4000 }).then(() => true).catch(() => false), 'Escape schließt den Assistenten')
    ok((await visibleContent(page)).ok && !(await covered(page)).overlay, 'danach ist die App normal bedienbar')
  } catch (e) { ok(false, `Test abgebrochen: ${e.message.split('\n')[0]}`) } finally { await app.close() }
  void dataDir
}
console.log(failures.length ? `\n${failures.length} Prüfung(en) fehlgeschlagen:\n${failures.map((f) => ' - ' + f).join('\n')}` : '\nAlle Erstellen-Prüfungen bestanden.')
process.exit(failures.length ? 1 : 0)
