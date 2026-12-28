// Abläufe, die ein Mensch wirklich macht. Aufgerufen von pruefen.mjs.
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
const here = dirname(fileURLToPath(import.meta.url))

/** Öffnet das Programm wie nach einem Doppelklick, mit den Angaben der Tauri-Hülle. */
async function launch(browser, web, boot, { last, context = {}, test = {} } = {}) {
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, ...context })
  const p = await ctx.newPage()
  p.errors = []
  p.on('pageerror', (e) => p.errors.push(String(e)))
  await p.route(/^https?:\/\/(?!127\.0\.0\.1)/, (r) => r.abort())
  await p.addInitScript(([t, b, last]) => {
    window.__trmTest = t; window.__TRM_BOOT__ = b
    if (last) localStorage.setItem('trm.lastVersion', last)
    // Merkt sich, wann das Startbild kam und ging.
    window.__sp = {}
    new MutationObserver(() => { const s = document.getElementById('splash'); if (s && !window.__sp.on) { window.__sp.on = performance.now(); window.__sp.mode = s.dataset.mode; window.__sp.text = s.innerText } if (s?.dataset.open !== undefined && !window.__sp.open) window.__sp.open = performance.now(); if (!s && window.__sp.on && !window.__sp.off) window.__sp.off = performance.now() }).observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ['data-open'] })
  }, [test, { version: '2.1.0', theme: 'dark', splash: 'full', motion: 'full', gpu: true, ...boot }, last])
  await p.addInitScript({ path: join(here, 'attrappe.js') })
  await p.goto(web.url)
  return p
}
const logged = (p) => p.evaluate(() => window.__calls.filter(([n, a]) => n === 'app.log' && /leer/.test(a?.msg)).map((c) => c[1].msg.slice(0, 90)).join(' | '))
const gone = (p) => p.waitForFunction(() => window.__sp.off, null, { timeout: 8000 }).then(() => p.evaluate(() => ({ ...window.__sp, ui: window.__uiReady, ms: window.__sp.off - window.__sp.on, open: window.__sp.open - window.__sp.on })))
const place = (p) => p.evaluate(() => { const r = document.querySelector('[data-brand-logo]').getBoundingClientRect(); return { w: r.width, o: getComputedStyle(document.querySelector('[data-brand-logo]')).opacity } })

async function splash({ browser, web, check }) {
  const one = async (name, boot, opt, test) => { const p = await launch(browser, web, boot, opt); try { await test(p) } catch (e) { check(`Startbild: ${name}`, false, String(e).slice(0, 1200)) } check(`Startbild: ${name}, keine Skriptfehler`, !p.errors.length, p.errors[0]); await p.context().close() }
  // Zeiten einzeln messen, sonst bremsen sich die Seiten gegenseitig.
  await one('voll', {}, {}, async (p) => {
    const r = await gone(p)
    check('Startbild: beim ersten Start voll', r.mode === 'full' && /TRM-?\s*Craft/.test(r.text.replace(/\s/g, '')), JSON.stringify(r))
    check('Startbild: voll bleibt unter 2,6 s, bedienbar ab 2,2 s', r.open < 2200 && r.ms < 2700, `${Math.round(r.open)} / ${Math.round(r.ms)} ms`)
    check('Startbild: Fenster erscheint mit dem ersten Bild', r.ui - r.on < 300, `${Math.round(r.ui - r.on)} ms`)
    const l = await place(p); check('Startbild: Logo sitzt danach in der Seitenleiste', l.w === 32 && l.o === '1', JSON.stringify(l))
  })
  await one('kurz', {}, { last: '2.1.0' }, async (p) => { const r = await gone(p); check('Startbild: danach kurz', r.mode === 'short' && r.open < 600 && r.ms < 1200, `${r.mode} ${Math.round(r.open)} / ${Math.round(r.ms)} ms`) })
  await one('kurz unter Windows', {}, { last: '2.1.0', context: { userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0' } }, async (p) => {
    const r = await gone(p); const usable = await p.evaluate(() => window.__usable)
    const still = await p.locator('main .page').evaluate((e) => !e.classList.contains('page-in'))
    // Die Attrappe meldet eine andere Version, deshalb ist hier der Dialog mit den Neuerungen offen.
    await p.waitForSelector('[data-overlay]'); await p.keyboard.press('Escape'); await p.waitForSelector('[data-overlay]', { state: 'detached' })
    await p.locator('nav [data-nav=updates]').first().click({ timeout: 5000 }); await p.waitForSelector('main [data-page=updates]')
    check('Startbild: erste Seite steht sofort voll da, erst danach blenden Seiten ein', still && await p.locator('main .page').evaluate((e) => e.classList.contains('page-in')))
    check('Startbild: unter Windows geht das Fenster mit dem Logo auf, bevor die App steht', r.mode === 'short' && r.ui - r.on < 60 && r.ui < usable && r.ms < 1200, JSON.stringify({ fenster: r.ui - r.on, bedienbar: usable - r.on, ende: r.ms }))
  })
  await one('Update', {}, { last: '2.0.0' }, async (p) => { const r = await gone(p); check('Startbild: nach einem Update voll mit Hinweis', r.mode === 'full' && r.text.includes('Neu in Version 2.1.0'), r.text) })
  await one('Einstellung kurz', { splash: 'short' }, {}, async (p) => { check('Startbild: Einstellung „kurz“', (await gone(p)).mode === 'short') })
  await one('weniger Bewegung', {}, { context: { reducedMotion: 'reduce' } }, async (p) => { const r = await gone(p); check('Startbild: weniger Bewegung nur als Blende', r.mode === 'fade' && r.ms < 900, `${r.mode} ${Math.round(r.ms)} ms`) })
  await one('Taste', {}, {}, async (p) => { await p.waitForSelector('#splash'); await p.waitForTimeout(250); await p.keyboard.press('Space'); const r = await gone(p); check('Startbild: Taste überspringt sofort', r.open < 900, `${Math.round(r.open)} ms`) })
  await one('Klick', {}, {}, async (p) => { await p.waitForSelector('#splash'); await p.waitForTimeout(250); await p.mouse.click(640, 400); const r = await gone(p); check('Startbild: Klick überspringt sofort', r.open < 900, `${Math.round(r.open)} ms`) })
  for (const [name, boot] of [['aus', { splash: 'off' }], ['Start in den Tray', { hidden: true }]]) await one(name, boot, {}, async (p) => { await p.waitForSelector('main [data-page=dashboard]'); check(`Startbild: ${name}`, await p.evaluate(() => !window.__sp.on && !!window.__uiReady)) })
  await one('langsam', {}, { last: '2.1.0', test: { slow: 1500 } }, async (p) => {
    await p.waitForSelector('.sp-wait[data-on]', { timeout: 3000 })
    await p.waitForTimeout(300)
    check('Startbild: wartet mit Hinweis statt Endlos-Kreis', await p.evaluate(() => /geprüft/.test(document.querySelector('.sp-wait').innerText) && !document.querySelector('.animate-spin')))
    await gone(p); check("Startbild: Wächter gegen leere Seiten schlägt nicht an", !p.errors.length); check('Startbild: endet, sobald alles da ist', await p.locator('main [data-page=dashboard]').isVisible())
  })
}

export async function flows(k) {
  const { browser, web, open, check, go, settle } = k
  await splash(k)
  const job = async (name, opt, fn) => {
    const p = await open(browser, web.url, opt)
    try { await fn(p) } catch (e) { check(name, false, String(e).split('\n').slice(0, 2).join(' ')) }
    check(`${name}: keine Skriptfehler`, !p.errors.length, [...new Set(p.errors)].slice(0, 2).join(' | '))
    await p.context().close()
  }
  const text = (p) => p.locator('main').innerText()
  const jobs = []
    jobs.push(() => job('Ansicht', {}, async (p) => {
      // Wartet auf die Zielbreite: Wie viele Bilder die Bewegung bekommt, hängt von der Last des Rechners ab.
      const shell = async (want, w) => { await p.waitForFunction(([s, w]) => document.documentElement.dataset.shell === s && Math.round(document.querySelector('nav').getBoundingClientRect().width) === w, [want, w], { timeout: 4000 }).catch(() => {}); return p.evaluate(() => [document.documentElement.dataset.shell, Math.round(document.querySelector('nav').getBoundingClientRect().width)]) }
      check('Ansicht: ab 1200 px groß', (await shell('large', 248)).join() === 'large,248')
      await p.keyboard.press('Control+b'); await settle(p)
      check('Ansicht: Strg+B klappt ein', (await shell('compact', 64)).join() === 'compact,64')
      check('Ansicht: Wahl wird gespeichert', await p.evaluate(async () => (await window.trm.invoke('settings.get')).ui.sidebar) === 'compact')
      await p.locator('[data-brand]').click(); await settle(p)
      check('Ansicht: Klick aufs Logo klappt aus', (await shell('large', 248)).join() === 'large,248')
      await p.setViewportSize({ width: 960, height: 700 }); await settle(p)
      check('Ansicht: schmales Fenster wird kompakt', (await shell('compact', 64)).join() === 'compact,64')
      check('Ansicht: Symbole haben Namen', await p.evaluate(() => [...document.querySelectorAll('nav button')].every((b) => b.title && (b.getAttribute('aria-label') || b.innerText.trim()))))
      await p.setViewportSize({ width: 1400, height: 800 }); await settle(p)
      check('Ansicht: breites Fenster wird wieder groß', (await shell('large', 248)).join() === 'large,248')
    }))
    jobs.push(() => job('Leistung', {}, async (p) => {
      const pop = p.locator('[role=dialog][data-popover], [data-popover]')
      await p.waitForFunction(() => /28/.test(document.querySelector('[data-perf]')?.innerText ?? ''))
      check('Leistung: Anzeige oben rechts mit Werten', /CPU\s*28\s*%\s*RAM\s*11,2\s*GB/.test((await p.locator('[data-perf]').innerText()).replace(/\s+/g, ' ')), await p.locator('[data-perf]').innerText())
      await p.locator('[data-perf]').click(); await settle(p)
      const t = await pop.innerText()
      check('Leistung: Fenster zeigt Speicher, Upload, Akku und Temperatur', ['182', '4,8', '86', '52', 'Survival mit Freunden'].every((x) => t.includes(x)), t.replace(/\s+/g, ' '))
      await p.keyboard.press('Escape'); await settle(p); check('Leistung: Esc schließt', await pop.count() === 0)
      check('Leistung: Einzelheiten werden nur bei offenem Fenster gemessen', (await p.evaluate(() => window.__calls.filter((c) => c[0] === 'window.usageDetails').map((c) => c[1]))).join() === 'true,false')
      await p.locator('[data-perf]').click(); await settle(p); await p.mouse.click(500, 700); await settle(p); check('Leistung: Klick daneben schließt', await pop.count() === 0)
      await p.locator('[data-perf]').click(); await settle(p); await pop.getByText('Diagnose öffnen').click(); await settle(p)
      check('Leistung: führt zur Diagnose', await p.locator('[data-page=diagnose]').isVisible())
    }))
    jobs.push(() => job('Suche', {}, async (p) => {
      await p.keyboard.press('Control+k'); await p.waitForSelector('[data-palette]'); await p.keyboard.type('Create'); await p.waitForTimeout(150); await p.keyboard.press('Enter'); await settle(p)
      check('Suche: Strg+K öffnet einen Server', await p.locator('[data-server-page=s1]').count() === 1)
      check('Suche: danach ist nichts mehr davor', await p.locator('[data-overlay]').count() === 0)
    }))
    jobs.push(() => job('Erstellen', {}, async (p) => {
      await p.locator('[data-new-server]').click(); await p.waitForSelector('[data-wizard]')
      const next = p.locator('[data-wizard]').getByRole('button', { name: 'Weiter' })
      await next.click(); await p.waitForTimeout(100); await next.click()
      check('Erstellen: ohne Namen geht es nicht weiter', await next.isDisabled())
      await p.locator('[data-wizard] input').first().fill('Mein Neuer'); await next.click(); await next.click(); await next.click()
      const make = p.locator('[data-wizard]').getByRole('button', { name: 'Server erstellen' })
      check('Erstellen: ohne EULA gesperrt', await make.isDisabled())
      await p.locator('[data-eula]').click(); await make.click()
      await p.waitForSelector('[data-server-page=neu3]', { timeout: 5000 }); await settle(p)
      // Früher blieb danach der abgedunkelte Hintergrund liegen: Das Fenster war schwarz und nicht klickbar.
      check('Erstellen: danach ist die Serverseite sichtbar und bedienbar', await p.locator('[data-overlay]').count() === 0 && await p.evaluate(() => !!document.elementFromPoint(innerWidth / 2, innerHeight / 2)?.closest('main')) && (await text(p)).includes('Mein Neuer'))
      check('Erstellen: Server steht in der Seitenleiste', (await p.locator('nav').innerText()).includes('Mein Neuer'))
    }))
    jobs.push(() => job('Dialoge', {}, async (p) => {
      await go(p, 'server', 's0'); await settle(p)
      await p.locator('main').getByRole('button', { name: /^Stoppen/ }).first().click(); await p.waitForTimeout(300)
      await p.keyboard.press('Control+k'); await p.waitForSelector('[data-palette]')
      const n = await p.locator('[data-overlay]').count(); await p.keyboard.press('Escape'); await settle(p)
      check('Dialoge: Esc schließt nur den obersten', await p.locator('[data-overlay]').count() === n - 1, `${n}`)
    }))
    jobs.push(() => job('Kacheln', {}, async (p) => {
      const order = () => p.evaluate(() => [...document.querySelectorAll('[data-tile]')].sort((a, b) => { const x = a.getBoundingClientRect(), y = b.getBoundingClientRect(); return x.top - y.top || x.left - y.left }).map((e) => e.dataset.tile))
      const a = await order(), grip = p.locator('[data-tile] [data-tile-grip], [data-tile][data-tile-grip]').first()
      const r = await grip.boundingBox(), to = await p.locator(`[data-tile="${a[2]}"]`).boundingBox()
      await p.mouse.move(r.x + 8, r.y + 8); await p.mouse.down(); await p.mouse.move(r.x + 40, r.y + 10, { steps: 4 })
      const id = await grip.evaluate((e) => e.closest('[data-tile]').dataset.tile), box = () => p.locator(`[data-tile="${id}"]`).boundingBox()
      const p1 = await box(); await p.mouse.move(r.x + 90, r.y + 30); await p.waitForTimeout(40); const p2 = await box()
      check('Kacheln: folgen dem Zeiger 1:1', Math.abs(p2.x - p1.x - 50) < 2 && Math.abs(p2.y - p1.y - 20) < 2, `${p2.x - p1.x}, ${p2.y - p1.y}`)
      await p.mouse.move(to.x + to.width / 2, to.y + to.height / 2, { steps: 8 }); await p.waitForTimeout(100); await p.mouse.up(); await p.waitForFunction(() => [...document.querySelectorAll('[data-tile]')].every((e) => !e.style.transform), null, { timeout: 5000 }).catch(() => {})
      const b = await order(), saved = await p.evaluate(async () => (await window.trm.invoke('settings.get')).ui.tiles)
      check('Kacheln: neue Reihenfolge bleibt und wird gespeichert', a.join() !== b.join() && saved.length > 0, `${a} → ${b} (${saved})`)
      check('Kacheln: rasten ein, ohne Rest zu verschieben', await p.evaluate(() => [...document.querySelectorAll('[data-tile]')].every((e) => !e.style.transform)))
    }))
    jobs.push(() => job('Seitenwechsel', {}, async (p) => {
      const pages = ['dashboard', 'problems', 'network', 'updates', 'mods', 'settings', 'diagnose', 'storage', 'security']
      await p.waitForTimeout(1800)
      const count = () => p.evaluate(() => document.querySelectorAll('*').length)
      await go(p, 'dashboard'); await settle(p); const before = await count()
      for (let i = 0; i < 120; i++) { await p.evaluate(([page, id]) => window.__emit('app.navigate', { page, id }), i % 4 === 3 ? ['server', `s${i % 3}`] : [pages[i % 9]]); if (i % 3 === 0) await p.waitForTimeout(8) }
      await go(p, 'dashboard'); await settle(p)
      check('Seitenwechsel: 120 schnelle Wechsel, Seite steht noch', await p.locator('[data-page=dashboard]').isVisible() && (await text(p)).length > 100)
      check('Seitenwechsel: es bleibt nichts liegen', Math.abs(await count() - before) < 30, `${before} → ${await count()}`)
      check('Seitenwechsel: kein leerer Bereich gemeldet', !(await logged(p)), await logged(p))
    }))
    jobs.push(() => job('Flackern', {}, async (p) => {
      await p.evaluate(() => { window.__node = document.querySelector('main [data-page]'); window.__swap = 0; new MutationObserver((l) => { for (const m of l) for (const n of m.removedNodes) if (n.nodeType === 1 && n.querySelectorAll('*').length > 6) window.__swap++ }).observe(document.querySelector('main'), { childList: true, subtree: true }); let shift = 0; new PerformanceObserver((l) => { for (const e of l.getEntries()) shift += e.value; window.__shift = shift }).observe({ type: 'layout-shift' }) })
      for (let i = 0; i < 40; i++) { await p.evaluate((i) => { for (const id of ['s0', 's1']) window.__emit('servers.stats', { id, sample: { t: Date.now(), cpu: 10 + (i * 7) % 60, ramMb: 4000 + i * 50, players: i % 9, tps: 20 - (i % 5) } }); window.__emit('system.usage', { cpu: 10 + (i * 9) % 80, ramUsedMb: 9000 + i * 100, ramTotalMb: 32768 }) }, i); await p.waitForTimeout(25) }
      const r = await p.evaluate(() => ({ same: window.__node.isConnected, swap: window.__swap, shift: window.__shift ?? 0 }))
      check('Flackern: Live-Werte bauen nichts neu auf und schieben nichts', r.same && r.swap === 0 && r.shift < 0.02, JSON.stringify(r))
    }))
    jobs.push(() => job('Konsole', { test: { logLines: 3000 } }, async (p) => {
      await go(p, 'server', 's0'); await settle(p); await p.locator('main [role=radiogroup]').first().locator('[role=radio]').nth(1).click(); await settle(p)
      const rows = () => p.evaluate(() => document.querySelectorAll('[data-console] *').length)
      check('Konsole: nur sichtbare Zeilen stehen im Dokument', await rows() < 900, String(await rows()))
      await p.evaluate(() => { for (let i = 0; i < 4000; i++) window.__emit('servers.log', { id: 's0', line: `[18:09:00 INFO]: Zeile ${i}` }) }); await p.waitForTimeout(600)
      check('Konsole: folgt dem Ende auch bei 4000 neuen Zeilen', (await p.locator('[data-console]').innerText()).includes('Zeile 3999') && await rows() < 900)
      const input = p.locator('[data-command]'); await input.fill('list'); await input.press('Enter'); await p.waitForTimeout(300)
      check('Konsole: Befehl wird gesendet', await p.evaluate(() => window.__calls.some(([n, a]) => n === 'servers.command' && a.command === 'list')))
    }))
    jobs.push(() => job('Viele Mods', { test: { servers: 20, mods: 200 } }, async (p) => {
      const t0 = Date.now(); await go(p, 'mods'); await p.waitForSelector('main [data-mods]'); await settle(p)
      check('Viele Mods: 200 Mods und 20 Server ohne Stocken', Date.now() - t0 < 3000, `${Date.now() - t0} ms`)
    }))
    jobs.push(() => job('Im Hintergrund', {}, async (p) => {
      await go(p, 'server', 's0'); await settle(p); await p.evaluate(() => { window.__emit('window.visible', false) }); await p.waitForTimeout(300)
      const n = await p.evaluate(() => window.__calls.length); await p.waitForTimeout(6000)
      check('Im Hintergrund: keine Abfragen', await p.evaluate(() => window.__calls.length) === n, `${await p.evaluate((n) => window.__calls.slice(n).map((c) => c[0]).join(), n)}`)
      check('Im Hintergrund: keine Animation läuft', await p.evaluate(() => document.getAnimations().filter((a) => a.playState === 'running').length) === 0)
      await p.evaluate(() => window.__emit('window.visible', true)); await p.waitForTimeout(300)
      check('Im Hintergrund: beim Einblenden wird nachgeladen', await p.evaluate(() => window.__calls.length) > n)
    }))
    jobs.push(() => job('Gelöscht', {}, async (p) => {
      await go(p, 'server', 's1'); await settle(p); await p.evaluate(() => window.trm.invoke('servers.delete', 's1')); await settle(p)
      check('Gelöscht: offene Serverseite führt zum Dashboard', await p.locator('[data-page=dashboard]').isVisible() && !(await p.locator('nav').innerText()).includes('Create'))
    }))
    jobs.push(() => job('Ausfall', { test: { fail: ['mods.installed', 'players.list', 'backups.list', 'worlds.list', 'schedules.list', 'files.list', 'net.info', 'updater.releases', 'storage.scan', 'diagnose.run', 'problems.list', 'security.list', 'sftp.status', 'remote.status', 'servers.softwareStatus', 'servers.properties.get', 'stats.history', 'net.join', 'players.positions'] } }, async (p) => {
      p.on('console', () => {})
      for (const pg of ['dashboard', 'problems', 'network', 'updates', 'mods', 'settings', 'diagnose', 'storage', 'security']) { await go(p, pg); await settle(p); const t = await text(p); check(`Ausfall: Seite ${pg} zeigt etwas`, t.trim().length > 30 && !/undefined|NaN|\[object/.test(t), t.slice(0, 80)) }
      await go(p, 'server', 's0'); await settle(p)
      for (let i = 0; i < 7; i++) { await p.locator('main [role=radiogroup]').first().locator('[role=radio]').nth(i).click(); await settle(p); const t = await text(p); check(`Ausfall: Reiter ${i + 1} zeigt etwas`, t.trim().length > 60 && !/undefined|NaN|\[object/.test(t)) }
      p.errors.length = 0
    }))
    jobs.push(() => job('Tastatur', {}, async (p) => {
      const seen = new Set(); let ring = 0
      for (let i = 0; i < 40; i++) { await p.keyboard.press('Tab'); const r = await p.evaluate(() => { const e = document.activeElement, c = getComputedStyle(e); return [e.getAttribute('aria-label') || e.innerText?.slice(0, 20), c.outlineStyle !== 'none' || c.boxShadow !== 'none'] }); seen.add(r[0]); if (r[1]) ring++ }
      check('Tastatur: Tab erreicht alles, mit sichtbarem Rahmen', seen.size > 18 && ring >= 38, `${seen.size} Ziele, ${ring}/40 mit Rahmen`)
    }))
  const calls = (p, name) => p.evaluate((n) => window.__calls.filter((c) => c[0] === n).map((c) => c[1]), name)
  const tab = (p, name) => p.locator('main [role=radiogroup]').first().getByRole('radio', { name }).click()
  const more = async (p, name) => { await p.locator('[data-tab-more]').click(); await p.getByRole('menuitem', { name }).click() }
  jobs.push(() => job('Eingaben', {}, async (p) => {
      await go(p, 'server', 's0'); await settle(p); await tab(p, 'Backups'); await settle(p)
      const keep = p.getByLabel('Letzte Backups behalten').last(); await keep.fill(''); await keep.pressSequentially('25', { delay: 60 })
      check('Eingaben: Zahlenfeld speichert nicht mitten im Tippen', (await calls(p, 'servers.update')).length === 0)
      await keep.press('Enter'); await p.waitForTimeout(150)
      check('Eingaben: Zahlenfeld speichert den fertigen Wert einmal', JSON.stringify((await calls(p, 'servers.update')).map((c) => c.patch.backup.keep)) === '[25]')
      await p.getByLabel('Sicherung löschen').first().click(); await p.waitForSelector('[data-ask-dialog]')
      check('Eingaben: Backup löschen fragt erst nach', (await calls(p, 'backups.delete')).length === 0)
      await p.locator('[data-ask-cancel]').click(); await settle(p); check('Eingaben: Abbrechen löscht nichts', (await calls(p, 'backups.delete')).length === 0)
      await p.getByLabel('Sicherung löschen').first().click(); await p.locator('[data-ask-confirm]').click(); await p.waitForTimeout(200); check('Eingaben: Bestätigen löscht genau eins', (await calls(p, 'backups.delete')).length === 1)
      await more(p, 'Zeitpläne'); await settle(p); await p.getByRole('button', { name: 'Aufgabe hinzufügen' }).click()
      const save = p.locator('main').getByRole('button', { name: 'Speichern' })
      await p.locator('main select').last().selectOption('command'); check('Eingaben: Zeitplan ohne Befehl lässt sich nicht speichern', await save.isDisabled())
      await p.locator('main select').last().selectOption('backup'); await p.locator('main select').first().selectOption('weekly')
      while (await p.locator('main [aria-pressed=true]').count()) await p.locator('main [aria-pressed=true]').first().click()
      check('Eingaben: Zeitplan ohne Wochentag lässt sich nicht speichern', await save.isDisabled())
      await p.locator('main select').first().selectOption('interval'); const n = p.locator('main input[inputmode=numeric]').first(); await n.fill('0'); await n.press('Enter'); check('Eingaben: „alle 0 Minuten“ wird zu 1', await n.inputValue() === '1')
  }))
  jobs.push(() => job('Späte Antworten', {}, async (p) => {
      await go(p, 'mods'); await p.waitForSelector('[data-mods]'); await settle(p)
      await p.evaluate(() => { window.__delay = (n, a) => (n === 'mods.search' && a.query === 'Luck' ? 1500 : 0) })
      const f = p.getByLabel('Suchen ...').or(p.locator('[data-mods] input[aria-label]')).first(); await f.fill('Luck'); await p.waitForFunction(() => window.__calls.some((c) => c[0] === 'mods.search' && c[1].query === 'Luck')); await f.fill('Chunky'); await p.waitForTimeout(2300)
      const t = await text(p); check('Späte Antworten: alte Suche überschreibt keine neue', t.includes('Chunky') && !t.includes('LuckPerms'), t.slice(0, 120))
  }))
  jobs.push(() => job('Alles aktualisieren', {}, async (p) => {
      await p.evaluate(() => { window.__delay = (n) => (n === 'mods.checkUpdates' ? 1200 : 0) })
      await go(p, 'updates'); await p.waitForFunction(() => /Alles aktualisieren \(3\)/.test(document.querySelector('main').innerText), null, { timeout: 4000 })
      await p.getByRole('button', { name: /Alles aktualisieren/ }).click(); await p.waitForTimeout(1800)
      check('Alles aktualisieren: Mods aller Server, aber keine Software laufender Server', (await calls(p, 'mods.update')).length === 2 && (await calls(p, 'servers.updateSoftware')).join() === 's2', JSON.stringify([await calls(p, 'mods.update'), await calls(p, 'servers.updateSoftware')]))
  }))
  await Promise.all([1, 2, 3, 4, 5].map(async () => { for (let j = jobs.shift(); j; j = jobs.shift()) await j() }))
}
