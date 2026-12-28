// Prüft die Oberfläche im Browser gegen ein nachgebautes Programm: node e2e/ui/pruefen.mjs [layout|klick|ablauf]
// layout: jede Seite in jeder Größe, Skalierung und Farbe. klick: jeder Knopf, groß und kompakt. ablauf: Startbild, Tastatur, Aufklappfelder.
import { cpus } from 'node:os'
import { clickAll } from '../clickall.mjs'
import { chromium, open, serve } from './hilfe.mjs'

const only = process.argv.slice(2).filter((a) => !a.startsWith('--'))
const want = (n) => !only.length || only.includes(n)
let failed = 0, passed = 0
const check = (name, ok, extra = '') => { if (ok) { passed++; if (process.env.LAUT) console.log(`OK     ${name} ${extra}`) } else { failed++; console.log(`FEHLER ${name}${extra ? ` – ${extra}` : ''}`) } }
const web = await serve()
const browser = await chromium.launch()

/** Läuft in der Seite: sucht Überbreite, abgeschnittene Beschriftungen, verdeckte Knöpfe und zu schwachen Kontrast. */
function audit() {
  const out = []
  const say = (kind, e, more = '') => out.push(`${kind}: „${(e.innerText || e.getAttribute('aria-label') || e.tagName).trim().replace(/\s+/g, ' ').slice(0, 40)}“ ${more}`)
  const main = document.querySelector('main'), W = innerWidth
  if (document.documentElement.scrollWidth > W + 1) out.push(`Fenster ist ${document.documentElement.scrollWidth - W} px zu breit`)
  const inScroller = (e) => { for (let p = e.parentElement; p && p !== document.body; p = p.parentElement) { const o = getComputedStyle(p).overflowX; if ((o === 'auto' || o === 'scroll') && p.scrollWidth > p.clientWidth + 1 && !p.matches('main, main > *, [data-page]')) return true } return false }
  const clipped = (e, x, y) => { for (let p = e.parentElement; p && p !== document.body; p = p.parentElement) { if (getComputedStyle(p).overflowY === 'visible') continue; const r = p.getBoundingClientRect(); if (x < r.left || x > r.right || y < r.top || y > r.bottom) return true } return false }
  const shown = (e) => { if (!e.checkVisibility()) return false; const r = e.getBoundingClientRect(), c = getComputedStyle(e); return r.width > 2 && r.height > 2 && !e.closest('.sr-only') && c.clipPath === 'none' && c.visibility !== 'hidden' && Number(c.opacity) > 0.05 }
  const rgb = (c) => { const m = c.match(/[\d.]+/g)?.map(Number) ?? [0, 0, 0, 0]; return [m[0], m[1], m[2], m[3] ?? 1] }
  const over = (a, b) => [0, 1, 2].map((i) => a[i] * a[3] + b[i] * (1 - a[3])).concat(1)
  const lum = (c) => { const [r, g, b] = c.map((v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4 }); return 0.2126 * r + 0.7152 * g + 0.0722 * b }
  const back = (e) => { const stack = []; for (let p = e; p; p = p.parentElement) { const c = getComputedStyle(p); if (c.backgroundImage !== 'none' && p !== document.body && p !== document.documentElement && !p.matches('[data-shell-bg]')) return null; const b = rgb(c.backgroundColor); if (b[3] > 0) stack.push(b); if (b[3] === 1) break } let base = rgb(getComputedStyle(document.documentElement).backgroundColor); for (const b of stack.reverse()) base = over(b, base); return base }
  for (const e of document.querySelectorAll('nav *, main *, header *')) {
    if (!shown(e)) continue
    const r = e.getBoundingClientRect(), c = getComputedStyle(e)
    if (main.contains(e) && r.right > W + 1 && !inScroller(e)) say('ragt hinaus', e, `${Math.round(r.right - W)} px`)
    const text = [...e.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())
    if (text) {
      const btn = e.closest('button, a, label')
      if (btn && c.textOverflow === 'ellipsis' && e.scrollWidth > e.clientWidth + 1 && !btn.title && !e.title) say('abgekürzt ohne Hinweis', e)
      if (btn && c.textOverflow !== 'ellipsis' && c.overflowX === 'hidden' && e.scrollWidth > e.clientWidth + 2) say('abgeschnitten', e)
      const bg = back(e)
      if (bg && !e.closest('[disabled], [aria-disabled=true]')) {
        let op = 1
        for (let p = e; p; p = p.parentElement) op *= Number(getComputedStyle(p).opacity)
        const f = rgb(c.color); f[3] *= op
        const a = lum(over(f, bg)), b = lum(bg)
        const k = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)
        const big = parseFloat(c.fontSize) >= 24 || (parseFloat(c.fontSize) >= 18.6 && Number(c.fontWeight) >= 700)
        if (k < (big ? 3 : 4.5) - 0.05) say('Kontrast', e, `${k.toFixed(2)}`)
      }
    }
    if (e.matches('button, a, input, select, [role=switch]') && r.top >= 0 && r.bottom <= innerHeight && r.right <= W) {
      const [x, y] = [r.x + r.width / 2, r.y + r.height / 2], t = document.elementFromPoint(x, y)
      if (t && !clipped(e, x, y) && !e.contains(t) && !t.contains(e) && !e.closest('label')?.contains(t) && !t.closest('header, [data-toast]') && !inScroller(e)) say('verdeckt', e, `von ${t.tagName}.${String(t.className?.baseVal ?? t.className).slice(0, 40)}`)
    }
  }
  return [...new Set(out)]
}
const go = async (p, page, id) => { await p.evaluate(([page, id]) => window.__emit('app.navigate', { page, id }), [page, id]); await p.waitForTimeout(60) }
/** Beendet laufende Übergänge und wartet, bis drei Bilder lang nichts mehr dazukommt. So hängt die Messung nicht an der Rechnerlast. */
const settle = async (p) => {
  await p.waitForTimeout(180)
  await p.waitForFunction(() => new Promise((r) => requestAnimationFrame(() => {
    const live = document.getAnimations().filter((a) => a.playState !== 'finished' && Number.isFinite(a.effect.getComputedTiming().endTime))
    for (const a of live) a.finish()
    window.__calm = live.length ? 0 : (window.__calm ?? 0) + 1
    if (window.__calm >= 3) window.__calm = 0, r(true); else r(false)
  })), null, { timeout: 15000 })
}
const TABS = 7

async function layout() {
  // Fenstergröße in echten Pixeln, Skalierung wie unter Windows eingestellt.
  const SIZES = [[1366, 768, 1], [1280, 800, 1], [1920, 1080, 1], [1920, 1080, 1.25], [1920, 1080, 1.5], [1920, 1200, 2], [900, 600, 1], [1100, 700, 1], [2560, 1440, 1]]
  const jobs = SIZES.flatMap(([w, h, k]) => ['dark', 'light'].map((theme) => ({ name: `${w}×${h} ${k * 100} % ${theme}`, width: w, height: h, scale: k, test: { settings: { theme } } })))
  jobs.push({ name: 'Schrift 125 %', width: 1366, height: 768, test: { settings: { ui: { fontScale: 1.25 } } } })
  jobs.push({ name: 'Englisch', width: 1280, height: 800, test: { settings: { language: 'en' } } })
  jobs.push({ name: '0 Server', width: 1280, height: 800, test: { servers: 0 } }, { name: '20 Server, 200 Mods', width: 1280, height: 800, test: { servers: 20, mods: 200 } }, { name: '20 Server kompakt', width: 960, height: 640, test: { servers: 20, mods: 200 } })
  jobs.push({ name: '2.2 leer', width: 1280, height: 800, test: { empty: true, settings: { discord: { enabled: false }, phone: { ntfy: false }, offsite: { kind: 'none', path: '' } } } }, { name: 'Test-Server', width: 960, height: 640, id: 's2', test: { test: true } })
  jobs.push({ name: 'Modpack-Server', width: 960, height: 640, id: 's1', test: { settings: { theme: 'light' } } })
  const one = async (j) => {
    const p = await open(browser, web.url, j)
    const look = async (what) => { await settle(p); const bad = await p.evaluate(audit); check(`${j.name}: ${what}`, !bad.length, `${bad.length}: ${bad.slice(0, 5).join(' | ')}`) }
    for (const page of ['dashboard', 'problems', 'network', 'updates', 'mods', 'statistics', 'diagnose', 'storage', 'security', 'settings']) { await go(p, page); await look(page) }
    const n = await p.locator('[data-section]').count()
    for (let i = 0; i < n; i++) { const s = p.locator('[data-section]').nth(i); await s.click(); await look(`Einstellungen/${await s.getAttribute('data-section')}`) }
    if (j.test.servers !== 0) {
      await go(p, 'server', j.id ?? 's0')
      await p.waitForSelector('[data-server-page]')
      for (let i = 0; i < TABS; i++) { await p.locator('main [role=radiogroup]').first().locator('[role=radio]').nth(i).click(); await look(`Server-Reiter ${i + 1}`) }
      await p.locator('[data-tab-more]').click()
      const m = await p.locator('[role=menuitem]').count()
      await p.keyboard.press('Escape')
      for (let i = 0; i < m; i++) { await p.locator('[data-tab-more]').click(); const it = p.locator('[role=menuitem]').nth(i); const nm = (await it.innerText()).trim(); await it.click(); await look(`Server/${nm}`) }
    }
    check(`${j.name}: keine Fehlermeldung in der Konsole`, !p.errors.length, [...new Set(p.errors)].slice(0, 3).join(' | '))
    await p.context().close()
  }
  const queue = [...jobs]
  await Promise.all(Array.from({ length: Math.max(3, cpus().length) }).map(async () => { for (let j = queue.shift(); j; j = queue.shift()) await one(j).catch((e) => check(j.name, false, String(e).split('\n')[0])) }))
}

async function clicks() {
  await Promise.all([['groß', 1366, 800], ['kompakt', 960, 640]].map(async ([label, width, height]) => {
    const p = await open(browser, web.url, { width, height })
    const wrap = (code) => `(function(){${code}})`
    await clickAll({
      script: (code, args = []) => p.evaluate(([c, a]) => (0, eval)(c).apply(null, a), [wrap(code), args]),
      asyncScript: (code, args = []) => p.evaluate(([c, a]) => new Promise((r) => (0, eval)(c).apply(null, [...a, r])), [wrap(code), args]),
      sleep: (ms) => p.waitForTimeout(ms), check: (n, ok, x) => check(`${label} ${n}`, ok, x),
    }, 'Survival mit Freunden')
    check(`${label}: keine Skriptfehler`, !p.errors.length, [...new Set(p.errors)].slice(0, 3).join(' | '))
  }))
}

const { flows } = await import('./ablauf.mjs')
if (want('layout')) await layout()
if (want('klick')) await clicks()
if (want('ablauf')) await flows({ browser, web, open, check, go, settle })
await browser.close(); web.close()
console.log(`${passed} bestanden, ${failed} Fehler`)
process.exit(failed ? 1 : 0)
