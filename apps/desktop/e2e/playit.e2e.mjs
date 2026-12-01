// E2E-Test für die playit.gg-Tunnel für Minecraft (Java) gegen den PRODUKTIONS-Build, mit einem Ersatz für die playit-API und den Agenten.
// Prüft den ganzen Weg: Tunnel einschalten, Verbindungslink, Tunnel anlegen, Adresse anzeigen, Join-Karte, Premium-Meldung, Neustart nach Absturz.
// Der ECHTE playit.gg-Dienst wird hier nicht angesprochen. Start:  pnpm build && xvfb-run -a pnpm --filter @trm/desktop e2e:playit
import { createRequire } from 'node:module'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { createServer as httpServer } from 'node:http'
import { createServer, Socket } from 'node:net'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { launch, readLog } from './harness.mjs'

const require = createRequire(import.meta.url)
const { Client } = require('ssh2')
const here = dirname(fileURLToPath(import.meta.url))
const failures = []
const ok = (cond, msg) => { if (!cond) { failures.push(msg); console.log(`  ✗ ${msg}`) } else console.log(`  ✓ ${msg}`) }
const freePort = () => new Promise((res) => { const s = createServer(); s.listen(0, '127.0.0.1', () => { const p = s.address().port; s.close(() => res(p)) }) })
const until = async (fn, ms = 15_000) => { const t0 = Date.now(); while (Date.now() - t0 < ms) { if (await fn()) return true; await new Promise((r) => setTimeout(r, 150)) } return false }

/** Ersatz für api.playit.gg. */
async function fakeApi(mode) {
  const tunnels = []; const creates = []
  const srv = httpServer((req, res) => {
    let body = ''
    req.on('data', (c) => (body += c))
    req.on('end', () => {
      const json = (status, data) => { res.setHeader('content-type', 'application/json'); res.end(JSON.stringify({ status, data })) }
      if (req.headers.authorization !== 'Agent-Key e2esecret0123456789abcdef') return json('error', { type: 'auth' })
      const b = body ? JSON.parse(body) : {}
      if (req.url === '/v1/agents/rundata') return json('success', { agent_id: 'agent-e2e', tunnels, pending: [] })
      if (req.url === '/tunnels/create') {
        creates.push(b)
        if (mode === 'premium-all') return json('fail', 'RequiresPlayitPremium')
        const n = tunnels.length + 1
        tunnels.push({ name: b.name, display_address: b.tunnel_type ? `meinserver${n}.joinmc.link` : `abc${n}.gl.at.ply.gg:1200${n}`, port_type: b.port_type, tunnel_type: b.tunnel_type })
        return json('success', { id: `t${n}` })
      }
      res.statusCode = 404; res.end('{}')
    })
  })
  await new Promise((r) => srv.listen(0, '127.0.0.1', r))
  return { url: `http://127.0.0.1:${srv.address().port}`, creates, tunnels, close: () => srv.close() }
}

async function session(mode, body) {
  const api = await fakeApi(mode)
  const e2eDir = mkdtempSync(join(tmpdir(), 'trm-e2e-playit-'))
  const secretFile = join(e2eDir, 'playit.toml')
  const env = { TRM_PLAYIT_API: api.url, TRM_PLAYIT_AGENT: join(here, 'fake-playit-agent.mjs'), TRM_PLAYIT_NODE: process.execPath, TRM_PLAYIT_SECRET_FILE: secretFile, E2E_DIR: e2eDir }
  const { app, page, dataDir, errors } = await launch({ servers: 2, extraEnv: env })
  try { await body({ page, api, e2eDir, dataDir }) } catch (e) { ok(false, `Test abgebrochen: ${e.message.split('\n')[0]}`) } finally { await app.close(); api.close() }
  const log = readLog(dataDir, 'main') + readLog(dataDir, 'renderer')
  ok(!/ ERROR /.test(log), `${mode}: Protokolle ohne Fehlerzeilen`)
  return { dataDir, errors }
}

console.log('\n== playit.gg: Java-Tunnel für Freunde ==')
await session('free', async ({ page, api, e2eDir, dataDir }) => {
  await page.locator('nav [data-nav="network"]').click()
  await page.locator('[data-playit="server"]').waitFor({ timeout: 8000 })
  await page.getByRole('switch', { name: 'Java-Tunnel' }).click()
  ok(await page.getByRole('button', { name: /Mit playit.gg verbinden/ }).first().waitFor({ timeout: 12_000 }).then(() => true).catch(() => false), 'Verbindungslink zum playit.gg-Konto wird angeboten')
  ok(api.creates.length === 0, 'vor der Bestätigung wird noch kein Tunnel angelegt')
  writeFileSync(join(e2eDir, 'approve.flag'), '1')
  const jl = page.locator('[data-playit="server"] [data-tunnel^="java:"][data-tunnel-state="ok"]')
  ok(await jl.waitFor({ timeout: 25_000 }).then(() => true).catch(() => false), 'nach der Bestätigung wird der Java-Tunnel angelegt')
  const jc = api.creates.find((x) => x.tunnel_type === 'minecraft-java')
  ok(jc?.port_type === 'tcp' && jc.origin.data.local_port === 25565 && jc.origin.data.local_ip === '127.0.0.1', 'Java-Tunnel: TCP auf Port 25565, lokal')
  const javaAddr = (await jl.innerText()).match(/\S+\.joinmc\.link/)?.[0]
  ok(!!javaAddr, `die Java-Adresse wird angezeigt (${javaAddr})`)
  const secrets = existsSync(join(dataDir, 'secrets.json')) ? readFileSync(join(dataDir, 'secrets.json'), 'utf8') : ''
  ok(secrets.includes('playit-secret') && !secrets.includes('e2esecret0123456789abcdef'), 'der Agent-Schlüssel liegt verschlüsselt im Schlüsselspeicher, nicht im Klartext')
  await page.locator('nav [data-nav="dashboard"]').click()
  ok(await page.getByText(javaAddr ?? 'x').first().waitFor({ timeout: 8000 }).then(() => true).catch(() => false), 'die Join-Karte auf dem Dashboard zeigt die playit-Adresse')
  // Agent stürzt ab: automatischer Neustart, Tunnel wird nicht doppelt angelegt
  const starts = () => (existsSync(join(e2eDir, 'agent-starts.log')) ? readFileSync(join(e2eDir, 'agent-starts.log'), 'utf8').trim().split('\n').length : 0)
  const before = starts()
  writeFileSync(join(e2eDir, 'crash.flag'), '1')
  ok(await until(() => starts() > before, 20_000), 'nach einem Absturz startet der Agent automatisch neu')
  await page.waitForTimeout(3000)
  ok(api.creates.filter((x) => x.tunnel_type === 'minecraft-java').length === 1, 'der Java-Tunnel wurde nur einmal bei playit angelegt')
  // Ausschalten entfernt den Wunsch (Tunnel bleibt bei playit bestehen, es wird nichts gelöscht)
  await page.locator('nav [data-nav="network"]').click()
  await page.getByRole('switch', { name: 'Java-Tunnel' }).click()
  ok(await page.locator('[data-playit="server"] [data-tunnel^="java:"]').count() === 0, 'ausgeschalteter Tunnel verschwindet aus der Anzeige')
})

console.log('\n== playit.gg: Konto lehnt Tunnel ab (Premium) ==')
await session('premium-all', async ({ page, e2eDir }) => {
  await page.locator('nav [data-nav="network"]').click()
  await page.locator('[data-playit="server"]').waitFor({ timeout: 8000 })
  await page.getByRole('switch', { name: 'Java-Tunnel' }).click()
  writeFileSync(join(e2eDir, 'approve.flag'), '1')
  const note = page.locator('[data-playit="server"] [data-state="premium"]')
  ok(await note.waitFor({ timeout: 25_000 }).then(() => true).catch(() => false), 'fehlendes Premium wird klar gemeldet')
  ok(/Premium/.test(await note.innerText()), 'die Meldung nennt Premium')
})

console.log(failures.length ? `\n${failures.length} Prüfung(en) fehlgeschlagen:\n${failures.map((f) => ' - ' + f).join('\n')}` : '\nAlle playit-Prüfungen bestanden.')
process.exit(failures.length ? 1 : 0)
