// Gemeinsame Hilfen für die Oberflächen-Tests gegen den Produktions-Build (apps/desktop/dist).
import { createRequire } from 'node:module'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { _electron } from 'playwright-core'

const require = createRequire(import.meta.url)
export const electronPath = require('electron')
export const appDir = join(dirname(fileURLToPath(import.meta.url)), '..')

export const NAV = [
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
// Alle Reiter eines Servers, die über die Server-Seite erreichbar sind.
export const TABS = ['console', 'players', 'files', 'worlds', 'backups', 'schedules', 'perf', 'network', 'mods', 'settings']

export const rec = (id, name) => ({ id, name, edition: 'java', loader: 'paper', mcVersion: '1.21.4', port: 25565, ramMb: 1024, jvmPreset: 'aikar', javaMajor: 21, launch: { type: 'jar', jar: 'server.jar' }, crossplay: false, limits: { priority: 'normal' }, backup: { keep: 10 }, notify: { desktop: true, discord: false, joins: false }, autoRestart: true, smartStart: { enabled: false, idleMinutes: 15 }, autostart: false, eulaAcceptedAt: null, createdAt: new Date().toISOString() })

/** Startet die echte App mit eigenem, leerem Datenordner. `extraEnv` z. B. für Fehlersimulation (TRM_SIMULATE). */
export async function launch({ servers = 0, extraEnv = {}, skipWait = false } = {}) {
  const home = mkdtempSync(join(tmpdir(), 'trm-e2e-'))
  const dataDir = join(home, 'TRM-Craft')
  mkdirSync(dataDir, { recursive: true })
  if (servers) writeFileSync(join(dataDir, 'servers.json'), JSON.stringify({ servers: Array.from({ length: servers }, (_, i) => rec(`s-000${i + 1}`, ['Test Eins', 'Test Zwei', 'Test Drei'][i] ?? `Test ${i + 1}`)) }))
  const env = { ...process.env, TRM_TEST_WEAK_ENCRYPTION: '1', XDG_CONFIG_HOME: home, APPDATA: home, TRM_DATA_DIR: dataDir, TRM_NO_EXTERNAL: '1', ...extraEnv }
  const app = await _electron.launch({ executablePath: electronPath, args: process.platform === 'linux' ? ['--no-sandbox', appDir] : [appDir], env })
  let page
  for (let i = 0; i < 150 && !page; i++) {
    for (const w of app.windows()) if (!w.isClosed() && !/splash|view=/.test(w.url()) && w.url() !== 'about:blank') page = w
    if (!page) await new Promise((r) => setTimeout(r, 200))
  }
  if (!page) throw new Error('Hauptfenster nicht gefunden')
  await page.setViewportSize({ width: 1300, height: 860 })
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  page.on('console', (m) => { if (m.type() === 'error') errors.push(`console: ${m.text().slice(0, 300)}`) })
  if (!skipWait) {
    await page.getByText("Los geht's").click({ timeout: 10_000 }).catch(() => {})
    await page.locator('[data-overlay="wizard"]').waitFor({ timeout: 1500 }).then(() => page.keyboard.press('Escape')).then(() => page.locator('[data-overlay="wizard"]').waitFor({ state: 'detached', timeout: 3000 })).catch(() => {})
    await page.waitForSelector('nav [data-nav="dashboard"]', { timeout: 15_000 })
    await page.waitForTimeout(500)
  }
  return { app, page, errors, dataDir }
}

/**
 * „Sichtbarer Inhalt“: Der Seitenbereich ist im Bild, hat Höhe, ist samt allen Eltern deckend (opacity 1) und enthält sichtbaren Text.
 * Gibt `{ ok, why }` zurück, damit Fehler erklärbar sind.
 */
export const visibleContent = (page) => page.evaluate(() => {
  const main = document.querySelector('main')
  const pg = main?.querySelector('[data-page]')
  if (!main || !pg) return { ok: false, why: 'kein main/[data-page] im DOM' }
  let op = 1
  for (let el = pg; el && el !== document.documentElement; el = el.parentElement) {
    const cs = getComputedStyle(el)
    op *= Number(cs.opacity)
    if (cs.visibility === 'hidden' || cs.display === 'none') return { ok: false, why: `${el.tagName} ist ${cs.display === 'none' ? 'display:none' : 'visibility:hidden'}` }
  }
  if (op < 0.99) return { ok: false, why: `opacity ${op.toFixed(2)}` }
  const r = pg.getBoundingClientRect()
  const m = main.getBoundingClientRect()
  if (r.height < 40) return { ok: false, why: `Höhe ${Math.round(r.height)} px` }
  if (r.bottom < m.top || r.top > m.bottom || r.right < m.left || r.left > m.right) return { ok: false, why: 'außerhalb des sichtbaren Bereichs' }
  const text = (pg.innerText || '').replace(/\s+/g, ' ').trim()
  if (text.length < 8) return { ok: false, why: `kaum Text (${text.length} Zeichen)` }
  return { ok: true, why: '' }
})

/** Wartet, bis die Seite sichtbaren Inhalt hat. Gibt Dauer in ms zurück oder `null` bei Zeitüberschreitung (+ Grund). */
export async function waitVisible(page, ms = 2500) {
  const t0 = Date.now()
  let v = await visibleContent(page)
  while (!v.ok && Date.now() - t0 < ms) { await page.waitForTimeout(50); v = await visibleContent(page) }
  return { ms: Date.now() - t0, ...v }
}

/** Liest ein Protokoll aus dem Datenordner (leer, wenn es nicht existiert). */
export const readLog = (dataDir, name) => { const f = join(dataDir, 'logs', `${name}.log`); return existsSync(f) ? readFileSync(f, 'utf8') : '' }
