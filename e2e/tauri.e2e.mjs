// Ende-zu-Ende-Test der Rust-Anwendung: startet die echte Tauri-App über WebDriver und klickt wie ein Mensch.
// Aufruf (Linux, mit virtuellem Bildschirm):  xvfb-run -a node e2e/tauri.e2e.mjs   (Programm vorher: cargo build -p trm-desktop)
import { spawn } from 'node:child_process'
import { mkdtempSync, readFileSync, existsSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { clickAll } from './clickall.mjs'

const exe = resolve(process.env.TRM_EXE ?? 'target/debug/trm-desktop' + (process.platform === 'win32' ? '.exe' : ''))
const dataDir = mkdtempSync(join(tmpdir(), 'trm-e2e-'))
const configDir = mkdtempSync(join(tmpdir(), 'trm-e2e-cfg-'))
const WIN = process.platform === 'win32'
const OWN = WIN ? 'windows' : 'linux', OTHER = WIN ? 'linux' : 'windows'
const own = { TRM_DATA_DIR: dataDir, XDG_CONFIG_HOME: configDir, ...(WIN ? { APPDATA: configDir, LOCALAPPDATA: join(configDir, 'local') } : {}) }
const PORT = 4444
const base = `http://127.0.0.1:${PORT}`
const DEBUG = 9222
let driver, app, sid, failed = 0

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
// Findet und klickt neu, falls die Oberfläche den Knopf dazwischen neu gezeichnet hat.
const clickOn = async (xpath, ms) => { for (let i = 0; ; i++) { try { return await click(await tryFind(xpath, ms)) } catch (e) { if (i > 4 || !/stale/.test(e.message)) throw e } } }
const text = (id) => wd('GET', S(`/element/${id}/text`))
const script = (js, args = []) => wd('POST', S('/execute/sync'), { script: js, args })
function check(name, ok, extra = '') { console.log(`${ok ? 'OK  ' : 'FEHLER'} ${name}${extra ? ' – ' + extra : ''}`); if (!ok) failed++ }
const settings = () => { const f = join(dataDir, 'settings.json'); return existsSync(f) ? JSON.parse(readFileSync(f, 'utf8')) : null }

try {
  if (WIN) {
    // Den Debug-Port öffnet hier eine Richtlinie: In Prozessen mit Administratorrechten übergeht WebView2 die Vorgaben des Treibers.
    app = spawn(exe, [], { stdio: 'inherit', env: { ...process.env, ...own } })
    let up = false
    for (let i = 0; i < 150 && !up; i++) { up = await fetch(`http://127.0.0.1:${DEBUG}/json/list`).then((r) => r.json()).then((l) => l.some((t) => t.type === 'page'), () => false); if (!up) await sleep(200) }
    check('WebView2 ist für den Treiber erreichbar', up)
  }
  driver = WIN ? spawn(process.env.TRM_NATIVE_DRIVER, [`--port=${PORT}`], { stdio: 'inherit' }) : spawn('tauri-driver', ['--port', String(PORT), ...(process.env.TRM_NATIVE_DRIVER ? ['--native-driver', process.env.TRM_NATIVE_DRIVER] : [])], { stdio: 'inherit', env: { ...process.env, ...own } })
  for (let i = 0; i < 50; i++) { try { await fetch(base + '/status'); break } catch { await sleep(200) } }
  const caps = WIN ? { browserName: 'webview2', 'ms:edgeOptions': { debuggerAddress: `127.0.0.1:${DEBUG}` } } : { 'tauri:options': { application: exe }, browserName: 'wry' }
  const created = await wd('POST', '/session', { capabilities: { alwaysMatch: caps } })
  sid = created.sessionId

  // 1. Willkommen-Dialog erscheint beim ersten Start und enthält keine Fehlermeldung zur Verbindung.
  const welcome = await tryFind("//*[contains(text(),'Willkommen bei TRM-Craft')]", 20000)
  check('Willkommen-Dialog beim ersten Start', !!welcome)
  // Beim ersten Start läuft die ganze Startanimation. Ein Klick überspringt sie nur, erst danach ist die App dran.
  let covered = true
  for (const end = Date.now() + 10000; covered && Date.now() < end;) { covered = await script("return !!document.querySelector('#splash:not([data-open])')"); if (covered) await sleep(100) }
  check('Startanimation gibt die App frei', !covered)
  const bodyText = await script('return document.body.innerText')
  check('keine „Verbindung fehlt“-Meldung', !/Verbindung zum Programm fehlt/.test(bodyText))
  // In kleinen Fenstern (Testrechner unter Windows) zeigt die kompakte Leiste nur Symbole, dort steht die Version in den Einstellungen.
  const small = (await script('return document.documentElement.dataset.shell')) === 'compact'
  const shownVersion = (bodyText.match(/v\d+\.\d+\.\d+\S*/) ?? [''])[0]
  check('Programmversion in der Seitenleiste', small ? /^\d+\.\d+\.\d+/.test(await script('return window.__TRM_BOOT__.version')) : !!shownVersion, shownVersion || `kompakt, ${await script('return innerWidth')} px`)

  // Systemauswahl: Das falsche System wird erklärt, das richtige ist vorausgewählt.
  const card = (x) => tryFind(`//button[@data-os='${x}']`)
  check('dieses System ist vorausgewählt', !!(await tryFind(`//button[@data-os='${OWN}' and @aria-checked='true']`)))
  await click(await card(OTHER))
  await clickOn("//button[contains(.,'Los geht')]")
  check('falsches System wird erklärt', !!(await tryFind("//*[@data-os-mismatch]")))
  if (process.env.TRM_SHOT) { await sleep(400); const b64 = await wd('GET', S('/screenshot')); (await import('node:fs')).writeFileSync(process.env.TRM_SHOT.replace('.png', '-auswahl.png'), Buffer.from(b64, 'base64')) }
  await click(await card(OWN))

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
  const dash = await tryFind("//*[@data-page='dashboard']//button[contains(.,'Create server')]")
  check('Dashboard sichtbar', !!dash)

  // 5. Unbekannte Befehle liefern einen deutlichen Fehler statt erfundener Daten.
  const err = await script('return window.__TAURI__.core.invoke("trm_invoke",{command:"gibt.es.nicht",args:null}).then(()=>"ok",(e)=>JSON.stringify(e))')
  check('unbekannter Befehl meldet einen Fehler', /Unbekannter Befehl/.test(err), err)

  // Tray und Schnellansicht (kleines eigenes Fenster).
  const ask = (command, args) => wd('POST', S('/execute/async'), {
    script: 'const cb=arguments[arguments.length-1];window.__TAURI__.core.invoke("trm_invoke",{command:arguments[0],args:arguments[1]}).then((v)=>cb({ok:v}),(e)=>cb({error:e}))',
    args: [command, args ?? null],
  }).then((r) => { if (r.error) throw new Error(`${command}: ${JSON.stringify(r.error)}`); return r.ok })
  const tray = await ask('tray.state')
  check('Tray-Zustand', tray.state === 'none' && tray.popup === null && /TRM-Craft/.test(tray.tooltip), JSON.stringify(tray))
  await ask('tray.action', { action: 'open-flyout' })
  let popup = null
  for (let i = 0; i < 40 && popup !== 'flyout'; i++) { await sleep(250); popup = (await ask('tray.state')).popup }
  check('Schnellansicht öffnet sich', popup === 'flyout', String(popup))
  await sleep(1200)
  if (process.env.TRM_SHOT) { const { spawnSync } = await import('node:child_process'); spawnSync('import', ['-window', 'root', process.env.TRM_SHOT.replace('.png', '-flyout.png')]) }
  await ask('popup.close')
  await sleep(500)
  check('Schnellansicht schließt sich', (await ask('tray.state')).popup === null)
  const upd = await ask('updater.getState')
  check('Updater antwortet', typeof upd.phase === 'string' && /^2\./.test(upd.currentVersion), JSON.stringify(upd))
  const diag = await ask('diagnose.run')
  check('Diagnose liefert Ergebnisse', diag.length >= 6 && diag.every((c) => c.label && c.status), `${diag.length} Punkte`)

  const sys = await ask('setup.state')
  check('Systemwahl gemerkt', sys.choice === OWN && sys.shared === null, JSON.stringify(sys.choice))
  // Bereich „System & Dual-Boot“ in den Einstellungen.
  await script("window.dispatchEvent(new KeyboardEvent('keydown',{key:',',ctrlKey:true,bubbles:true}))")
  await clickOn("//button[@data-section='system']")
  check('Einstellungen: System & Dual-Boot', !!(await tryFind("//*[@data-dual='off']")) && !!(await tryFind("//*[@data-import]")))
  if (process.env.TRM_SHOT) { await sleep(800); const b64 = await wd('GET', S('/screenshot')); (await import('node:fs')).writeFileSync(process.env.TRM_SHOT.replace('.png', '-system.png'), Buffer.from(b64, 'base64')) }
  await clickOn("//nav//button[contains(.,'Dashboard')]")

  // Zweites Fenster auf demselben Datenordner: muss sich mit einer verständlichen Meldung beenden (leerer PATH: kein Hinweisfenster).
  const second = await new Promise((done) => {
    let out = ''
    const c = spawn(exe, [], { env: { ...process.env, ...own, ...(WIN ? {} : { PATH: '' }) } })
    const t = setTimeout(() => c.kill(), 15000)
    c.stderr.on('data', (d) => { out += d })
    c.on('close', (code) => { clearTimeout(t); done({ code, out }) })
  })
  // Unter Windows steht die Meldung nur im Hinweisfenster (kein Konsolenprogramm), deshalb zählt dort: Es läuft nicht weiter.
  check('zweites Fenster wird abgelehnt', WIN ? second.code !== 0 : second.code === 1 && /läuft bereits/.test(second.out), `Code ${second.code}`)

  // Jede Seite und jeder Knopf (auf Deutsch, danach zurück).
  await wd('POST', S('/timeouts'), { script: 120000 })
  const asyncScript = (js, args = []) => wd('POST', S('/execute/async'), { script: js, args })
  const all = async (server) => {
    await ask('settings.update', { language: 'de' }); await sleep(600)
    await clickAll({ script, asyncScript, sleep, check }, server)
    await ask('settings.update', { language: 'en', theme: 'dark' }); await sleep(600)
  }
  if (process.env.TRM_E2E_OFFLINE) await all(null)

  // 6. Echter Server über den Assistenten: Mojang und Adoptium werden wirklich geladen (abschaltbar mit TRM_E2E_OFFLINE=1).
  if (!process.env.TRM_E2E_OFFLINE) {
    const invoke = (command, args) => wd('POST', S('/execute/async'), {
      script: 'const cb=arguments[arguments.length-1];window.__TAURI__.core.invoke("trm_invoke",{command:arguments[0],args:arguments[1]}).then((v)=>cb({ok:v}),(e)=>cb({error:e}))',
      args: [command, args ?? null],
    }).then((r) => { if (r.error) throw new Error(`${command}: ${JSON.stringify(r.error)}`); return r.ok })
    const button = (label) => `//div[@role='dialog']//button[normalize-space()='${label}' and not(@disabled)]`
    await wd('POST', S('/timeouts'), { script: 120000 })
    await clickOn("//button[contains(.,'New server') or contains(.,'Create server') or contains(.,'Create your first')]")
    await clickOn("//button[@role='radio'][.//div[normalize-space()='Vanilla']]")
    await clickOn(button('Next'))
    const firstVersion = await tryFind("//div[@role='dialog']//button[@aria-pressed='true' and contains(@class,'font-mono')]", 20000)
    // Während der Einblendung ist der Text für WebDriver noch unsichtbar und damit leer.
    let version = ''
    for (let i = 0; firstVersion && !version && i < 50; i++) { version = await text(firstVersion); if (!version) await sleep(200) }
    check('Versionsliste von Mojang geladen', /^\d+\.\d+/.test(version), version)
    await clickOn(button('Next'))
    const name = await tryFind("//div[@role='dialog']//input[@maxlength='40']")
    await wd('POST', S(`/element/${name}/value`), { text: 'E2E' })
    for (let i = 0; i < 3; i++) { await clickOn(button('Next')); await sleep(500) }
    check('ohne EULA-Häkchen bleibt „Erstellen“ gesperrt', !(await tryFind(button('Create server'), 500)))
    await clickOn("//button[@role='checkbox']")
    await clickOn(button('Create server'))
    const start = await tryFind("//button[@aria-label='Start']", 180000)
    if (!start) console.log(await script('return document.querySelector("[role=alert]")?.innerText ?? document.body.innerText'))
    check('Server erstellt, Server-Seite offen', !!start)
    const [srv] = await invoke('servers.list')
    await invoke('servers.update', { id: srv.id, patch: { ramMb: 1024 } })
    await clickOn("//button[@aria-label='Start']")
    let st = ''
    for (let i = 0; i < 360 && !['running', 'crashed'].includes(st); i++) { await sleep(500); st = (await invoke('servers.list'))[0].status }
    check('echter Minecraft-Server läuft', st === 'running', st)
    if (st !== 'running') console.log((await invoke('servers.logs', srv.id)).slice(-15).join('\n'))
    check('Konsole zeigt die Ausgabe', !!(await tryFind("//*[contains(text(),'Done (')]", 10000)))
    if (process.env.TRM_SHOT) { const b64 = await wd('GET', S('/screenshot')); (await import('node:fs')).writeFileSync(process.env.TRM_SHOT.replace('.png', '-server.png'), Buffer.from(b64, 'base64')) }

    await all('E2E')
    check('Server läuft nach dem Klick-Test weiter', (await invoke('servers.list'))[0].status === 'running')

    // Mit Hintergrundbetrieb verschwindet nur das Fenster, der Server läuft weiter.
    const closeBtn = "document.querySelector(\"button[aria-label='Close'],button[aria-label='Schließen']\").click()"
    await script(closeBtn)
    await sleep(1500)
    check('Hintergrundbetrieb: Server läuft nach dem Schließen weiter', (await invoke('servers.list'))[0].status === 'running')
    await invoke('settings.update', { runInBackground: false })
    await invoke('servers.update', { id: srv.id, patch: { autostart: true } })

    // 7. Fenster schließen, während der Server läuft: Er wird sauber gestoppt, danach endet die App. Nichts bleibt übrig.
    const dir = join(dataDir, 'servers', srv.id)
    const log = () => readFileSync(join(dir, 'logs', 'latest.log'), 'utf8')
    await script(closeBtn).catch(() => {})
    const lock = join(dataDir, 'trm-craft.lock')
    for (let i = 0; i < 120 && existsSync(lock); i++) await sleep(500)
    check('App gibt den Datenordner frei', !existsSync(lock))
    const saved = /Stopping server[\s\S]*Saving worlds[\s\S]*(the_nether|DIM-1|All dimensions are saved)/.test(log()) && existsSync(join(dir, 'world', 'level.dat'))
    check('Welt wurde beim Schließen gespeichert', saved)
    if (!saved) { const { readdirSync } = await import('node:fs'); console.log(log().split('\n').slice(-25).join('\n'), readdirSync(dir), readdirSync(join(dir, 'world'))) }
    if (process.platform === 'linux') {
      const { readdirSync } = await import('node:fs')
      const left = readdirSync('/proc').filter((x) => /^\d+$/.test(x)).filter((x) => { try { return readFileSync(`/proc/${x}/cmdline`, 'utf8').startsWith(dataDir) } catch { return false } })
      check('kein Java-Prozess übrig', left.length === 0, left.join(','))
    }
    sid = undefined

    // 8. Betrieb ohne Fenster (systemd-Dienst): Der Server mit Autostart läuft an und wird mit SIGTERM sauber gestoppt.
    if (process.platform === 'linux') {
      const { DISPLAY, WAYLAND_DISPLAY, ...bare } = process.env
      const svc = spawn(exe, ['--headless'], { env: { ...bare, ...own } })
      let out = ''; let code = null
      svc.stderr.on('data', (d) => { out += d }); svc.on('close', (c) => { code = c })
      const before = Date.now()
      let up = false
      for (let i = 0; i < 180 && !up && code === null; i++) { await sleep(500); up = existsSync(join(dir, 'logs', 'latest.log')) && /Done \(/.test(log()) && (await import('node:fs')).statSync(join(dir, 'logs', 'latest.log')).mtimeMs > before }
      check('Dienst ohne Bildschirm startet den Server', up, out.trim().split('\n').pop())
      svc.kill('SIGTERM')
      for (let i = 0; i < 120 && code === null; i++) await sleep(500)
      check('Dienst beendet sich sauber', code === 0 && !existsSync(lock) && /All dimensions are saved|Saving worlds/.test(log()), `Code ${code}`)
      const list = JSON.parse(readFileSync(join(dataDir, 'servers.json'), 'utf8'))
      check('laufender Server ist fürs Fortsetzen gemerkt', list.resume?.includes(srv.id))
    }
  }
} catch (e) {
  console.error('Test abgebrochen:', e.message)
  if (process.env.TRM_SHOT) { try { const b64 = await wd('GET', S('/screenshot')); (await import('node:fs')).writeFileSync(process.env.TRM_SHOT.replace('.png', '-fehler.png'), Buffer.from(b64, 'base64')) } catch { /* Sitzung schon beendet */ } }
  failed++
} finally {
  try { if (sid) await wd('DELETE', S('')) } catch { /* ignorieren */ }
  driver?.kill()
  app?.kill()
  for (const d of [dataDir, configDir]) { try { rmSync(d, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 }) } catch (e) { console.log('Testordner bleibt liegen:', e.message) } }
}
console.log(failed ? `\n${failed} Prüfung(en) fehlgeschlagen` : '\nAlle Prüfungen bestanden')
process.exit(failed ? 1 : 0)
