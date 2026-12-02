// E2E: Smart-Start (Schlafmodus) und Live-Karte gegen den PRODUKTIONS-Build mit Ersatz-Server.
// Start:  pnpm build && xvfb-run -a pnpm --filter @trm/desktop e2e:smart
import net from 'node:net'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { launch, readLog } from './harness.mjs'

const here = dirname(fileURLToPath(import.meta.url))
const fake = join(here, '..', '..', '..', 'packages', 'servers', 'test', 'fake-mc.mjs')
const failures = []
const ok = (cond, msg) => { if (!cond) { failures.push(msg); console.log(`  ✗ ${msg}`) } else console.log(`  ✓ ${msg}`) }
const until = async (fn, ms = 15_000) => { const t0 = Date.now(); while (Date.now() - t0 < ms) { if (await fn()) return true; await new Promise((r) => setTimeout(r, 200)) } return false }
const vi = (n) => { const o = []; do { let b = n & 127; n >>>= 7; if (n) b |= 128; o.push(b) } while (n); return Buffer.from(o) }
const pk = (id, body) => { const p = Buffer.concat([vi(id), body]); return Buffer.concat([vi(p.length), p]) }
const st = (t) => Buffer.concat([vi(Buffer.byteLength(t)), Buffer.from(t)])
/** Versucht, dem Server wie ein Spieler beizutreten. Liefert die Antwort (Kick-Text). */
const tryJoin = (port) => new Promise((res) => {
  const c = net.connect(port, '127.0.0.1', () => { c.write(pk(0, Buffer.concat([vi(767), st('localhost'), Buffer.from([port >> 8, port & 255]), vi(2)]))); c.write(pk(0, Buffer.concat([st('Max'), Buffer.alloc(16)]))) })
  let acc = ''; c.on('data', (d) => (acc += d.toString())); c.on('close', () => res(acc)); c.on('error', () => res(acc))
})

console.log('\n== Smart-Start & Live-Karte ==')
const { app, page, dataDir } = await launch({ extraEnv: { TRM_FAKE_INSTALL: '1', TRM_FAKE_SERVER: fake, TRM_SMART_IDLE_MS: '4000' } })
const inv = (cmd, args) => page.evaluate(([c, a]) => window.trm.invoke(c, a), [cmd, args])
const view = async (id) => (await inv('servers.list')).find((s) => s.id === id)
try {
  const rec = await inv('servers.create', { token: 'e2e', input: { name: 'Schlaf', loader: 'paper', mcVersion: '1.21.4', ramMb: 2048, acceptEula: true } })
  const id = rec.id
  ok((await view(id)).smartStart?.enabled === false, 'Smart-Start ist standardmäßig AUS')
  ok(!(await view(id)).sleeping, 'ohne Smart-Start schläft nichts')

  await inv('servers.update', { id, patch: { smartStart: { enabled: true, idleMinutes: 5 } } })
  ok(await until(async () => (await view(id)).sleeping === true, 5000), 'mit Smart-Start schläft der gestoppte Server (Port ist belegt)')
  const msg = await tryJoin(rec.port)
  ok(msg.includes('wacht') || msg.includes('aufwach'), 'Beitrittsversuch: Hinweis „Server wacht auf“')
  ok(await until(async () => (await view(id)).status === 'running', 25_000), 'der Server startet durch den Beitritt')
  ok(!(await view(id)).sleeping, 'laufend schläft er nicht')

  // Live-Karte: Spieler joinen -> Positionen
  await inv('servers.command', { id, command: 'join Alice' }); await inv('servers.command', { id, command: 'join Bob' })
  ok(await until(async () => (await view(id)).players.length === 2, 8000), 'zwei Spieler online')
  const pos = await until(async () => (await inv('players.positions', id)).length === 2, 8000)
  ok(pos, 'Live-Positionen für beide Spieler')
  const p = await inv('players.positions', id)
  ok(p.every((x) => Number.isFinite(x.x) && Number.isFinite(x.z) && x.dim === 'overworld'), 'Positionen sind Zahlen mit Dimension')
  await page.locator('nav [data-nav="dashboard"]').click()
  await page.getByText(rec.name).first().click()
  await page.locator('nav [data-nav="players"]').click()
  ok(await page.locator('[data-livemap]').first().waitFor({ timeout: 8000 }).then(() => true).catch(() => false), 'Live-Karte erscheint im Tab „Spieler“')
  ok(await until(async () => Number(await page.locator('[data-livemap]').first().getAttribute('data-livemap')) === 2, 8000), 'Karte zeigt beide Spieler')

  // Schlafen, wenn leer
  await inv('servers.command', { id, command: 'leave Alice' }); await inv('servers.command', { id, command: 'leave Bob' })
  ok(await until(async () => (await view(id)).sleeping === true, 40_000), 'leerer Server geht nach der Wartezeit schlafen')
  ok(await until(async () => (await view(id)).status === 'stopped', 5000), 'Status ist „gestoppt“ (schläft)')

  // Ausschalten räumt auf
  await inv('servers.update', { id, patch: { smartStart: { enabled: false, idleMinutes: 5 } } })
  ok(await until(async () => !(await view(id)).sleeping, 5000), 'Smart-Start aus: Port wird wieder freigegeben')
  const free = await new Promise((r) => { const s = net.createServer().once('error', () => r(false)).listen(rec.port, '0.0.0.0', () => s.close(() => r(true))) })
  ok(free, 'der Port ist wirklich frei')
  const errs = readLog(dataDir, 'main').split('\n').filter((l) => /\bERROR\b/.test(l) && !/Unbehandelt/.test(l))
  ok(errs.length === 0, `Protokolle ohne Fehlerzeilen${errs.length ? ': ' + errs[0] : ''}`)
} catch (e) { failures.push(`Test abgebrochen: ${e.message}`); console.log(`  ✗ Test abgebrochen: ${e.message}`) }
await app.close().catch(() => {})
if (failures.length) { console.log(`\n${failures.length} Prüfung(en) fehlgeschlagen.`); process.exit(1) }
console.log('\nAlle Smart-Start-Prüfungen bestanden.')
