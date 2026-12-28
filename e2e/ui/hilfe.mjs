// Startet einen kleinen Webserver für die gebaute Oberfläche und öffnet Seiten mit dem nachgebauten Programm.
import { createReadStream, existsSync } from 'node:fs'
import { createServer } from 'node:http'
import { createRequire } from 'node:module'
import { dirname, extname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
export const { chromium } = createRequire(import.meta.url)('playwright')
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.png': 'image/png', '.woff2': 'font/woff2' }

export async function serve(dist = process.env.TRM_DIST ?? join(here, '../../apps/ui/dist')) {
  const root = resolve(dist)
  const s = createServer((q, r) => {
    const f = join(root, decodeURIComponent(new URL(q.url, 'http://x').pathname).replace(/\/$/, '/index.html'))
    if (!f.startsWith(root) || !existsSync(f)) { r.writeHead(404); return r.end() }
    r.writeHead(200, { 'content-type': TYPES[extname(f)] ?? 'application/octet-stream' }); createReadStream(f).pipe(r)
  })
  await new Promise((ok) => s.listen(0, '127.0.0.1', ok))
  return { url: `http://127.0.0.1:${s.address().port}/`, close: () => s.close() }
}

/** `o`: { width, height, scale, test (siehe attrappe.js), context }. Bei `scale` wird das Fenster wie unter Windows kleiner. */
export async function open(browser, url, { width = 1280, height = 800, scale = 1, test = {}, context = {}, query = '' } = {}) {
  const ctx = await browser.newContext({ viewport: { width: Math.round(width / scale), height: Math.round(height / scale) }, deviceScaleFactor: scale, ...context })
  const page = await ctx.newPage()
  page.errors = []
  page.on('pageerror', (e) => page.errors.push(String(e)))
  page.on('console', (m) => { if (m.type() === 'error' && !/Failed to load resource/.test(m.text())) page.errors.push(m.text()) })
  await page.route(/^https?:\/\/(?!127\.0\.0\.1)/, (r) => r.abort())
  // Das Startbild hat eigene Tests (ablauf.mjs) und bleibt sonst aus.
  await page.addInitScript((t) => { window.__trmTest = t; window.__TRM_BOOT__ = { version: '2.1.0', splash: 'off', theme: t.settings?.theme ?? 'dark', gpu: true } }, test)
  await page.addInitScript({ path: join(here, 'attrappe.js') })
  await page.goto(url + query)
  await page.waitForSelector('nav [data-nav=dashboard]')
  return page
}
