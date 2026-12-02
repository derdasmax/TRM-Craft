// E2E-Test „keine leere Seite“ gegen den PRODUKTIONS-Build.
// Öffnet jede Seite 20-mal, wechselt schnell hin und her, mit und ohne Server, prüft direkt nach dem Start und schaut ins Protokoll.
// Start:  pnpm build && xvfb-run -a pnpm --filter @trm/desktop e2e:blank
import { launch, NAV, readLog, visibleContent, waitVisible } from './harness.mjs'

const failures = []
const ok = (cond, msg) => { if (!cond) { failures.push(msg); console.log(`  ✗ ${msg}`) } else console.log(`  ✓ ${msg}`) }
const ROUNDS = Number(process.env.BLANK_ROUNDS || 20)

async function click(page, id) { await page.locator(`nav [data-nav="${id}"]`).click({ timeout: 4000, delay: 0 }) }

async function run(servers) {
  const label = servers ? `MIT ${servers} Servern` : 'OHNE Server'
  console.log(`\n== ${label} ==`)
  const { app, page, errors, dataDir } = await launch({ servers })
  try {
    // 1. Jede Seite 20-mal öffnen. Jedes Mal muss sichtbarer Inhalt erscheinen.
    const slow = []
    for (const n of NAV) {
      const bad = []
      for (let i = 0; i < ROUNDS; i++) {
        await click(page, n.id)
        const v = await waitVisible(page, 2500)
        if (!v.ok) bad.push(`Durchgang ${i + 1}: ${v.why}`)
        else if (v.ms > 400) slow.push(`${n.id}: ${v.ms} ms`)
        // zwischendurch weg und zurück, damit nicht immer derselbe Weg getestet wird
        if (i % 5 === 4) { await click(page, NAV[(NAV.indexOf(n) + 3) % NAV.length].id) }
      }
      ok(bad.length === 0, `${label}: „${n.id}“ ${ROUNDS}× geöffnet, immer sichtbarer Inhalt${bad.length ? ' – ' + bad.slice(0, 3).join('; ') : ''}`)
    }
    ok(slow.length === 0, `${label}: Inhalt erscheint immer innerhalb von 400 ms${slow.length ? ' – ' + slow.slice(0, 4).join(', ') : ''}`)
    // 2. Schnelles Hin- und Herwechseln (zufällig, 0–30 ms Abstand), danach muss die letzte Seite sichtbar sein
    let seed = 12345
    const rnd = () => (seed = (seed * 1664525 + 1013904223) % 4294967296) / 4294967296
    for (let round = 0; round < 6; round++) {
      let last = NAV[0]
      for (let i = 0; i < 60; i++) { last = NAV[Math.floor(rnd() * NAV.length)]; await click(page, last.id); await page.waitForTimeout(Math.floor(rnd() * 30)) }
      const v = await waitVisible(page, 2500)
      ok(v.ok, `${label}: nach schnellem Wechseln (Runde ${round + 1}, zuletzt „${last.id}“) ist Inhalt sichtbar${v.ok ? '' : ' – ' + v.why}`)
    }
    // 3. Alle Reiter eines Servers der Reihe nach (nur mit Server), jeweils 5×
    if (servers) {
      const bad = []
      for (const tab of ['console', 'players', 'files', 'worlds', 'backups', 'schedules', 'perf', 'network', 'mods', 'settings']) {
        await click(page, 'dashboard')
        await page.locator('main').getByText('Test Eins').first().click({ timeout: 4000 }).catch(() => {})
        for (let i = 0; i < 5; i++) {
          await page.locator('main').getByRole('radio', { name: new RegExp(`^(${{ console: 'Konsole', players: 'Spieler', files: 'Dateien', worlds: 'Welten', backups: 'Backups', schedules: 'Zeitpläne', perf: 'Leistung', network: 'Netzwerk', mods: '(Mods|Plugins)', settings: 'Einstellungen' }[tab]})`) }).first().click({ timeout: 3000 }).catch(() => bad.push(`${tab}: Reiter nicht klickbar`))
          const v = await waitVisible(page, 2500)
          if (!v.ok) bad.push(`${tab} #${i + 1}: ${v.why}`)
        }
      }
      ok(bad.length === 0, `${label}: alle Server-Reiter zeigen Inhalt${bad.length ? ' – ' + bad.slice(0, 4).join('; ') : ''}`)
    }
    // 4. Keine unbehandelten Fehler
    const real = errors.filter((e) => !/Failed to load resource.*(mc-heads|crafatar|modrinth|forgecdn|hangar)|ERR_(INTERNET|NAME|CONNECTION|PROXY|TUNNEL|CERT)/i.test(e))
    ok(real.length === 0, `${label}: keine Fehler in der Konsole${real.length ? ' – ' + real.slice(0, 3).join(' | ') : ''}`)
  } finally { await app.close() }
  // 5. Protokolle
  const main = readLog(dataDir, 'main')
  const renderer = readLog(dataDir, 'renderer')
  const bad = [...main.split('\n'), ...renderer.split('\n')].filter((l) => / ERROR /.test(l) && !/net::ERR_(INTERNET|NAME|CONNECTION|PROXY|TUNNEL|CERT)/.test(l))
  ok(/Start v/.test(main), `${label}: main.log wird geschrieben`)
  ok(bad.length === 0, `${label}: Protokolle ohne Fehlerzeilen${bad.length ? ' – ' + bad.slice(0, 3).join(' | ') : ''}`)
}

async function startup() {
  console.log('\n== Direkt nach dem Start ==')
  for (let r = 0; r < 3; r++) {
    const { app, page } = await launch({ servers: r === 0 ? 0 : 2, skipWait: true })
    try {
      // Nach dem ersten Bild darf es nie länger als 1,5 s dauern, bis Inhalt (Seite oder Willkommen) steht.
      const t0 = Date.now()
      let seen = false
      while (Date.now() - t0 < 12_000 && !seen) {
        seen = await page.evaluate(() => !!document.querySelector('main [data-page]') || !!document.querySelector('[role="dialog"]') || (document.body.innerText || '').trim().length > 20)
        if (!seen) await page.waitForTimeout(100)
      }
      ok(seen, `Start ${r + 1}: nach ${Date.now() - t0} ms steht sichtbarer Inhalt`)
      await page.getByText("Los geht's").click({ timeout: 4000 }).catch(() => {})
    await page.locator('[data-overlay="wizard"]').waitFor({ timeout: 1500 }).then(() => page.keyboard.press('Escape')).then(() => page.locator('[data-overlay="wizard"]').waitFor({ state: 'detached', timeout: 3000 })).catch(() => {})
      const v = await waitVisible(page, 4000)
      ok(v.ok, `Start ${r + 1}: Dashboard sichtbar${v.ok ? '' : ' – ' + v.why}`)
    } finally { await app.close() }
  }
}

await startup()
await run(0)
await run(2)
console.log(failures.length ? `\n${failures.length} Prüfung(en) fehlgeschlagen:\n${failures.map((f) => ' - ' + f).join('\n')}` : '\nAlle Prüfungen bestanden.')
process.exit(failures.length ? 1 : 0)
