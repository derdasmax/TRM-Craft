// Ende-zu-Ende-Test der Rust-Anwendung: startet die echte Tauri-App über WebDriver und klickt wie ein Mensch.
// Aufruf (Linux, mit virtuellem Bildschirm):  xvfb-run -a node e2e/tauri.e2e.mjs   (Programm vorher: cargo build -p trm-desktop)
import { spawn } from 'node:child_process'
import { mkdtempSync, readFileSync, existsSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

const exe = resolve(process.env.TRM_EXE ?? 'target/debug/trm-desktop' + (process.platform === 'win32' ? '.exe' : ''))
const dataDir = mkdtempSync(join(tmpdir(), 'trm-e2e-'))
const PORT = 4444
const base = `http://127.0.0.1:${PORT}`
let driver, sid, failed = 0

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
async function wd(method, path, body) {
  const r = await fetch(base + path, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined })
  const j = await r.json()
  if (j.value?.error) throw new Error(`${j.value.error}: ${j.value.message}`)
  return j.value
}
const S = (p) => `/session/${sid}${p}`
const find = (xpath) => wd('POST', S('/element'), { using: 'xpath', value: xpath }).then((e) => Object.values(e)[0])
const tryFind = async (xpath, ms = 8000) => { const end = Date.now() + ms; while (Date.now() < end) { try { return await find(xpath) } catch { await sleep(200) } } return null }
const click = (id) => wd('POST', S(`/element/${id}/click`), {})
const text = (id) => wd('GET', S(`/element/${id}/text`))
const script = (js, args = []) => wd('POST', S('/execute/sync'), { script: js, args })
function check(name, ok, extra = '') { console.log(`${ok ? 'OK  ' : 'FEHLER'} ${name}${extra ? ' – ' + extra : ''}`); if (!ok) failed++ }
const settings = () => { const f = join(dataDir, 'settings.json'); return existsSync(f) ? JSON.parse(readFileSync(f, 'utf8')) : null }

try {
  driver = spawn('tauri-driver', ['--port', String(PORT)], { stdio: 'inherit', env: { ...process.env, TRM_DATA_DIR: dataDir } })
  for (let i = 0; i < 50; i++) { try { await fetch(base + '/status'); break } catch { await sleep(200) } }
  const caps = { 'tauri:options': { application: exe }, browserName: 'wry' }
  const created = await wd('POST', '/session', { capabilities: { alwaysMatch: caps } })
  sid = created.sessionId

  // 1. Willkommen-Dialog erscheint beim ersten Start und enthält keine Fehlermeldung zur Verbindung.
  const welcome = await tryFind("//*[contains(text(),'Willkommen bei TRM-Craft')]", 20000)
  check('Willkommen-Dialog beim ersten Start', !!welcome)
  const bodyText = await script('return document.body.innerText')
  check('keine „Verbindung fehlt“-Meldung', !/Verbindung zum Programm fehlt/.test(bodyText))
  check('Programmversion in der Titelleiste', /v\d+\.\d+\.\d+/.test(bodyText), (bodyText.match(/v\d+\.\d+\.\d+\S*/) ?? [''])[0])

  // 2. Sprache auf Englisch stellen und „Los geht's“: Einstellungen müssen in der Datei auf der Platte landen.
  const en = await tryFind("//button[normalize-space()='English']")
  await click(en)
  await sleep(500)
  const go = await tryFind("//button[normalize-space()='Get started' or contains(.,'Los geht')]")
  check('Weiter-Schaltfläche gefunden', !!go)
  await click(go)
  await sleep(800)
  check('Sprachwechsel wird gespeichert', settings()?.language === 'en', `language=${settings()?.language}`)
  check('Onboarding abgeschlossen wird gespeichert', settings()?.onboardingDone === true)

  // 3. Fenster-Schaltflächen sprechen mit dem Rust-Teil.
  // Nach dem Onboarding öffnet sich absichtlich der Assistent für den ersten Server.
  const wizard = await tryFind("//*[contains(text(),'Create a new server')]")
  check('Server-Assistent öffnet sich nach dem Onboarding', !!wizard)
  await script("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}));window.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))")
  await sleep(1200)
  const maxBtn = await tryFind("//button[@aria-label='Maximize' or @aria-label='Maximieren']")
  check('Maximieren-Schaltfläche vorhanden', !!maxBtn)
  if (process.env.TRM_SHOT) { const b64 = await wd('GET', S('/screenshot')); (await import('node:fs')).writeFileSync(process.env.TRM_SHOT, Buffer.from(b64, 'base64')) }
  if (maxBtn) { await click(maxBtn); await sleep(800); const m = await script('return window.__TAURI__.core.invoke("trm_invoke",{command:"window.isMaximized",args:null})'); check('Fenster wurde maximiert', m === true, String(m)) }

  // 4. Dashboard: keine Server, kein Absturz.
  const dash = await tryFind("//*[contains(text(),'Your servers') or contains(text(),'Deine Server')]")
  check('Dashboard sichtbar', !!dash)

  // 5. Unbekannte Befehle liefern einen deutlichen Fehler statt erfundener Daten.
  const err = await script('return window.__TAURI__.core.invoke("trm_invoke",{command:"bench.run",args:null}).then(()=>"ok",(e)=>JSON.stringify(e))')
  check('nicht umgesetzter Befehl meldet ehrlich', /noch nicht umgesetzt/.test(err), err)
} catch (e) {
  console.error('Test abgebrochen:', e.message)
  failed++
} finally {
  try { if (sid) await wd('DELETE', S('')) } catch { /* ignorieren */ }
  driver?.kill()
  rmSync(dataDir, { recursive: true, force: true })
}
console.log(failed ? `\n${failed} Prüfung(en) fehlgeschlagen` : '\nAlle Prüfungen bestanden')
process.exit(failed ? 1 : 0)
