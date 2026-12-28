// Klick-Test: Jede Seite, jeder Einstellungsbereich, jeder Reiter und jeder sichtbare Knopf wird einmal angeklickt.
// Geprüft wird: kein Skriptfehler, keine leere Seite, kein Knopf liegt unter etwas anderem (nicht klickbar).
// Ausgelassen werden Knöpfe, die Daten ändern oder ein Fenster des Betriebssystems öffnen.
const SKIP = String.raw`exportieren|ordner|wählen|durchsuchen|hochladen|speichern unter|protokoll|löschen|entfernen|zurücksetzen|beenden|schließen|minimier|maximier|kill|stopp|herunterfahren|papierkorb leeren|quarantäne|deinstall|wiederherstell|zurückreisen|erstellen|neu starten|neustart|importieren|installieren|herunterladen|aktualisieren auf|jetzt neu|aufräumen|bereinigen|anwenden|übernehmen|bannen|rauswerfen|kicken|op$|als dienst|bei der anmeldung|english|alle server|benchmark starten|ausschalten|freigeben|einrichten|verbinden|anmelden`

/** Läuft in der Seite und klickt alles unter `main` durch. */
const SWEEP = `
const [skip, max, keepTabs] = arguments, done = arguments[arguments.length - 1];
(async () => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const no = new RegExp(skip, 'i');
  const sel = 'main button:not([disabled]), main [role=button]:not([aria-disabled=true]), main [role=tab], main [role=radio], main summary';
  const shown = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden' };
  // Ragt der Knopf aus einem zugeklappten oder gescrollten Bereich heraus, ist er nicht verdeckt, sondern gerade nicht zu sehen.
  const clipped = (e, x, y) => { for (let p = e.parentElement; p; p = p.parentElement) { if (getComputedStyle(p).overflowY === 'visible') continue; const r = p.getBoundingClientRect(); if (x < r.left || x > r.right || y < r.top || y > r.bottom) return true } return false };
  // Hinweise, die kurz über der Seite schweben, zählen nicht.
  const floats = (e) => { for (let p = e; p; p = p.parentElement) if (getComputedStyle(p).position === 'fixed') return true; return false };
  const tabs = document.querySelector('main [role=radiogroup]');
  const dialogs = () => document.querySelectorAll('[role=dialog],[data-overlay]').length;
  const out = { clicked: 0, names: [], empty: [], covered: [], stuck: [] };
  const seen = new Set();
  const start = Date.now();
  while (out.clicked < max && Date.now() - start < 45000) {
    const el = [...document.querySelectorAll(sel)].find((e) => !seen.has(e) && shown(e));
    if (!el) break;
    seen.add(el);
    const name = (el.innerText || el.getAttribute('aria-label') || el.title || '').trim().replace(/\\s+/g, ' ');
    if (!name || el.dataset.section || no.test(name) || (keepTabs && tabs && tabs.contains(el))) continue;
    let top = null, under = false, out_of_view = false;
    // Laufende Animationen abwarten, bevor ein Knopf als verdeckt gilt.
    for (let i = 0; i < 6; i++) {
      el.scrollIntoView({ block: 'center', behavior: 'instant' }); await wait(i ? 150 : 20);
      const r = el.getBoundingClientRect();
      const x = r.x + r.width / 2, y = r.y + r.height / 2;
      out_of_view = !el.isConnected || clipped(el, x, y);
      top = document.elementFromPoint(x, y);
      under = top && y > 0 && y < innerHeight && !el.contains(top) && !top.contains(el) && !floats(top);
      if (!under) break;
    }
    if (out_of_view) continue;
    if (under) { out.covered.push(name.slice(0, 40) + ' unter ' + top.tagName + '.' + String(top.className).slice(0, 40)); continue }
    el.click(); out.clicked++; out.names.push(name.slice(0, 24));
    await wait(70);
    for (let i = 0; i < 12 && dialogs(); i++) {
      const o = { key: 'Escape', bubbles: true };
      (document.activeElement || document.body).dispatchEvent(new KeyboardEvent('keydown', o));
      await wait(100);
    }
    if (dialogs()) { const d = document.querySelector('[role=dialog],[data-overlay]'); out.stuck.push(name.slice(0, 40) + ' [' + (d.getAttribute('aria-label') || d.innerText || d.className).slice(0, 80) + ']'); break }
    const m = document.querySelector('main');
    if (!m || m.getBoundingClientRect().height < 50 || (m.innerText || '').trim().length < 5) { await wait(500); if ((document.querySelector('main')?.innerText || '').trim().length < 5) { out.empty.push(name.slice(0, 40)); break } }
  }
  done(out);
})().catch((e) => done({ crash: String(e) }));`

const CATCH = `
window.confirm = () => false; window.alert = () => {};
if (!window.__errs) {
  window.__errs = [];
  window.addEventListener('error', (e) => window.__errs.push(String(e.message)));
  window.addEventListener('unhandledrejection', (e) => window.__errs.push('Promise: ' + (e.reason?.message ?? e.reason?.error ?? e.reason)));
  const old = console.error; console.error = (...a) => { window.__errs.push(a.map(String).join(' ').slice(0, 300)); old(...a) };
}`
const HARMLESS = /Failed to load resource|Load failed|mc-heads|ResizeObserver|Kein Zugriff|nicht erreichbar/i

/** `t`: { script, asyncScript, sleep, check }. `server`: Name eines vorhandenen Servers, dann werden auch alle Reiter geprüft. */
export async function clickAll(t, server) {
  await t.script(CATCH)
  let total = 0
  const nav = async (id) => {
    await t.script("document.querySelector(`nav [data-nav=\"${arguments[0]}\"]`).click()", [id])
    await t.sleep(350)
  }
  const sweep = async (label, goto, keepTabs = false, max = 60) => {
    await goto()
    const before = await t.script('return window.__errs.length')
    const r = await t.asyncScript(SWEEP, [SKIP, max, keepTabs])
    await t.sleep(150)
    const errs = (await t.script('return window.__errs.slice(arguments[0])', [before])).filter((e) => !HARMLESS.test(e))
    const bad = [r.crash, ...(r.empty ?? []).map((x) => `leer nach „${x}“`), ...(r.covered ?? []).map((x) => `verdeckt: ${x}`), ...(r.stuck ?? []).map((x) => `Dialog schließt nicht: ${x}`), ...errs].filter(Boolean)
    total += r.clicked ?? 0
    t.check(`Klicks: ${label}`, bad.length === 0, bad.length ? bad.slice(0, 4).join(" | ") : `${r.clicked}`)
    if (process.env.CLICK_DEBUG) console.log("     ", r.names?.join(" · "))
  }
  for (const id of ['dashboard', 'problems', 'network', 'updates', 'mods', 'statistics']) await sweep(`Seite ${id}`, () => nav(id))
  // Diese Seiten haben keinen eigenen Eintrag in der Seitenleiste. Die Schnellsuche kennt sie.
  for (const [id, find] of [['security', 'Sicherheit|Security'], ['diagnose', 'Diagnose|Diagnostics'], ['storage', 'Speicher|Storage']]) {
    await sweep(`Seite ${id}`, async () => {
      await t.script("dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }))")
      await t.sleep(500)
      await t.script("[...document.querySelectorAll('[data-palette] [role=option], [data-palette] button')].find((e) => new RegExp(arguments[0]).test(e.innerText)).click()", [find])
      await t.sleep(400)
    })
  }
  await nav('settings')
  const sections = await t.script("return [...document.querySelectorAll('[data-section]')].map((e) => e.dataset.section)")
  t.check('Einstellungen haben alle Bereiche', sections.length >= 13, sections.join(','))
  for (const s of sections) {
    await sweep(`Einstellungen ${s}`, async () => {
      await nav('settings')
      await t.script("document.querySelector(`[data-section=\"${arguments[0]}\"]`).click()", [s])
      await t.sleep(300)
    })
  }
  if (server) {
    const open = async () => {
      await nav('dashboard')
      await t.script("[...document.querySelectorAll('nav [data-server]')].find((e) => (e.innerText + e.title).includes(arguments[0])).click()", [server])
      await t.sleep(350)
    }
    await open()
    const tabs = await t.script("return [...document.querySelector('main [role=radiogroup]').querySelectorAll('[role=radio]')].map((e) => e.innerText.trim())")
    await t.script("document.querySelector('[data-tab-more]').click()")
    await t.sleep(300)
    const more = await t.script("return [...document.querySelectorAll('[role=menu] [role=menuitem]')].map((e) => e.innerText.trim())")
    await t.script("document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))")
    t.check('Server-Seite hat alle Reiter', tabs.length >= 6 && more.length >= 4, [...tabs, ...more].join(', '))
    for (let i = 0; i < more.length; i++) {
      await sweep(`Reiter ${more[i]}`, async () => {
        await open()
        await t.script("document.querySelector('[data-tab-more]').click()")
        await t.sleep(300)
        await t.script("document.querySelectorAll('[role=menu] [role=menuitem]')[arguments[0]].click()", [i])
        await t.sleep(400)
      }, true)
    }
    for (let i = 0; i < tabs.length; i++) {
      await sweep(`Reiter ${tabs[i]}`, async () => {
        await open()
        await t.script("document.querySelector('main [role=radiogroup]').querySelectorAll('[role=radio]')[arguments[0]].click()", [i])
        await t.sleep(400)
      }, true)
    }
  }
  await nav('dashboard')
  t.check('genug Knöpfe geprüft', total > 60, String(total))
}
