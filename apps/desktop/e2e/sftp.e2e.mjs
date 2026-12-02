// E2E-Test für den eingebauten SFTP-Server gegen den PRODUKTIONS-Build: Einrichtung über die Oberfläche, danach echte SFTP-Verbindungen.
// Start:  pnpm build && xvfb-run -a pnpm --filter @trm/desktop e2e:sftp
import { createRequire } from 'node:module'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:net'
import { join } from 'node:path'
import { launch, readLog } from './harness.mjs'

const require = createRequire(import.meta.url)
const { Client } = require('ssh2')
const failures = []
const ok = (cond, msg) => { if (!cond) { failures.push(msg); console.log(`  ✗ ${msg}`) } else console.log(`  ✓ ${msg}`) }
const freePort = () => new Promise((res) => { const s = createServer(); s.listen(0, '127.0.0.1', () => { const p = s.address().port; s.close(() => res(p)) }) })
const connect = (port, username, password) => new Promise((resolve, reject) => {
  const client = new Client()
  client.on('ready', () => client.sftp((e, sftp) => (e ? reject(e) : resolve({ client, sftp })))).on('error', reject).on('close', () => reject(new Error('geschlossen')))
  client.connect({ host: '127.0.0.1', port, username, password, readyTimeout: 6000 })
})
const call = (fn) => new Promise((res, rej) => fn((e, v) => (e ? rej(e) : res(v))))
const applied = (page) => page.waitForFunction(() => [...document.querySelectorAll('button')].find((b) => b.textContent === 'Übernehmen')?.disabled === true, null, { timeout: 8000 })
const fails = async (p) => p.then(() => false, () => true)

console.log('\n== SFTP-Server ==')
const { app, page, dataDir, errors } = await launch({ servers: 2 })
const A = join(dataDir, 'servers', 's-0001')
mkdirSync(join(A, 'plugins'), { recursive: true }); mkdirSync(join(dataDir, 'servers', 's-0002'), { recursive: true })
writeFileSync(join(A, 'server.properties'), 'motd=Hallo\n'); writeFileSync(join(dataDir, 'servers', 's-0002', 'geheim.txt'), 'x')
writeFileSync(join(dataDir, 'außerhalb.txt'), 'draußen')
try {
  await page.locator('nav [data-nav="settings"]').click()
  await page.locator('[data-section="netzwerk"]').click()
  const section = page.locator('[data-sftp="section"]')
  await section.waitFor({ timeout: 8000 })
  const sw = page.getByRole('switch', { name: 'SFTP-Server' })
  ok((await sw.getAttribute('aria-checked')) === 'false', 'SFTP ist standardmäßig AUS')

  // Port einstellen (frei) und Konflikt-Erkennung prüfen
  const portInput = page.getByLabel('SFTP-Port')
  const busy = createServer(); await new Promise((r) => busy.listen(0, '0.0.0.0', r)); const busyPort = busy.address().port
  const good = await freePort()
  await portInput.fill(String(busyPort)); await page.getByRole('button', { name: 'Übernehmen' }).click(); await applied(page)
  await sw.click()
  ok(await page.locator('[data-state="error"]').filter({ hasText: /schon von einem anderen Programm/ }).waitFor({ timeout: 6000 }).then(() => true).catch(() => false), 'belegter Port wird erkannt und verständlich gemeldet')
  ok((await page.getByText('läuft', { exact: true }).count()) === 0, 'bei Port-Konflikt steht der Server nicht auf „läuft“')
  await portInput.fill(String(good)); await page.getByRole('button', { name: 'Übernehmen' }).click(); await applied(page)
  ok(await page.getByText('läuft', { exact: true }).first().waitFor({ timeout: 6000 }).then(() => true).catch(() => false), 'mit freiem Port läuft der Server')
  busy.close()

  // Host-Key-Fingerprint wird angezeigt
  const fpText = await page.locator('text=/^SHA256:/').first().textContent({ timeout: 4000 }).catch(() => '')
  ok(/^SHA256:[A-Za-z0-9+/]{43}$/.test(fpText ?? ''), `Fingerprint des Host-Keys wird angezeigt (${fpText})`)

  // Benutzer über die Oberfläche anlegen
  const createUser = async (name, access) => {
    await page.getByRole('button', { name: 'Benutzer anlegen' }).first().click()
    const form = page.locator('[data-sftp="user-form"]')
    await form.getByLabel('Benutzername').fill(name)
    await form.getByRole('button', { name: 'Erzeugen' }).click()
    const pw = await form.getByLabel('Passwort', { exact: true }).inputValue()
    await form.getByLabel('Zugriff auf Test Eins').selectOption(access)
    await form.getByRole('button', { name: 'Benutzer anlegen' }).click()
    await page.locator('[data-sftp="user-form"]').waitFor({ state: 'detached', timeout: 6000 })
    return pw
  }
  const pwAlice = await createUser('alice', 'rw')
  const pwBob = await createUser('bob', 'ro')
  ok(pwAlice.length >= 12 && pwAlice !== pwBob, 'der Passwort-Generator liefert lange, verschiedene Passwörter')
  ok(await page.getByText('Lesen und Schreiben').count() === 0 && (await page.locator('text=/alice/').count()) > 0, 'Benutzer erscheinen in der Liste')

  // Echte SFTP-Verbindungen
  ok(await fails(connect(good, 'alice', 'falsches-Passwort-1')), 'falsches Passwort wird abgelehnt')
  const a = await connect(good, 'alice', pwAlice)
  const list = (await call((cb) => a.sftp.readdir('/', cb))).map((x) => x.filename)
  ok(list.length === 1 && list[0] === 'Test-Eins', `alice sieht nur ihren Server (${list.join(',')})`)
  ok((await call((cb) => a.sftp.readdir('/Test-Eins', cb))).map((x) => x.filename).sort().join() === 'plugins,server.properties', 'Ordner auflisten')
  await call((cb) => a.sftp.writeFile('/Test-Eins/plugins/test.jar', 'JAR', cb))
  ok(readFileSync(join(A, 'plugins', 'test.jar'), 'utf8') === 'JAR', 'Datei hochladen')
  ok((await call((cb) => a.sftp.readFile('/Test-Eins/plugins/test.jar', cb))).toString() === 'JAR', 'Datei herunterladen')
  await call((cb) => a.sftp.rename('/Test-Eins/plugins/test.jar', '/Test-Eins/plugins/neu.jar', cb))
  ok(existsSync(join(A, 'plugins', 'neu.jar')) && !existsSync(join(A, 'plugins', 'test.jar')), 'umbenennen')
  ok(await fails(call((cb) => a.sftp.readFile('/Test-Eins/../Test-Zwei/geheim.txt', cb))), 'Ausbruch mit ../ in anderen Server scheitert')
  ok(await fails(call((cb) => a.sftp.readFile('/Test-Eins/../../außerhalb.txt', cb))), 'Ausbruch mit ../ aus dem Datenordner scheitert')
  ok(await fails(call((cb) => a.sftp.readFile('/../../außerhalb.txt', cb))), 'Ausbruch mit /../ scheitert')
  // Mod-Erkennung: Datei erscheint im Mod-Bereich, Meldung kommt
  ok(await page.getByRole('status').filter({ hasText: /per SFTP hochgeladen/ }).first().waitFor({ timeout: 6000 }).then(() => true).catch(() => false), 'App meldet: Mod/Plugin wurde per SFTP hochgeladen')
  await page.locator('nav [data-nav="mods"]').click()
  ok(await page.getByText('neu.jar').first().waitFor({ timeout: 6000 }).then(() => true).catch(() => false), 'die hochgeladene Datei erscheint im Mod-Bereich')
  await page.locator('nav [data-nav="settings"]').click()
  await page.locator('[data-section="netzwerk"]').click()
  await section.waitFor()

  // Aktive Verbindungen + Trennen
  const row = page.locator('li').filter({ hasText: 'alice' }).filter({ has: page.getByRole('button', { name: 'Trennen' }) }).first()
  ok(await row.waitFor({ timeout: 6000 }).then(() => true).catch(() => false), 'die aktive Verbindung steht in der Liste')
  const closed = new Promise((res) => a.client.on('close', () => res(true)))
  await row.getByRole('button', { name: 'Trennen' }).click()
  ok(await Promise.race([closed, new Promise((r) => setTimeout(() => r(false), 6000))]), '„Trennen“ beendet die Verbindung')

  // Nur-Lesen-Benutzer
  const b = await connect(good, 'bob', pwBob)
  ok((await call((cb) => b.sftp.readFile('/Test-Eins/server.properties', cb))).toString().includes('motd'), 'Nur-Lesen-Benutzer darf lesen')
  ok(await fails(call((cb) => b.sftp.writeFile('/Test-Eins/neu.txt', 'x', cb))), 'Nur-Lesen-Benutzer darf nicht schreiben')
  ok(await fails(call((cb) => b.sftp.unlink('/Test-Eins/server.properties', cb))), 'Nur-Lesen-Benutzer darf nicht löschen')
  b.client.end()

  // Löschen zum Schluss + Verlauf in der Oberfläche
  const a2 = await connect(good, 'alice', pwAlice)
  await call((cb) => a2.sftp.unlink('/Test-Eins/plugins/neu.jar', cb)); a2.client.end()
  ok(!existsSync(join(A, 'plugins', 'neu.jar')), 'löschen')
  await page.locator('[data-sftp="audit"]').getByRole('button').first().click()
  const hist = page.locator('[data-sftp="audit"]')
  for (const word of ['Hochgeladen', 'Gelöscht', 'Anmeldung fehlgeschlagen', 'Abgelehnt']) ok(await hist.getByText(word).first().waitFor({ timeout: 4000 }).then(() => true).catch(() => false), `Verlauf zeigt „${word}“`)

  // Karte im Reiter „Dateien“
  await page.locator('nav [data-nav="server"]').click()
  await page.locator('main').getByRole('radio', { name: /^Dateien/ }).first().click()
  ok(await page.locator('[data-sftp="server-card"]').getByText(`:${good}`).first().waitFor({ timeout: 5000 }).then(() => true).catch(() => false), 'Server-Karte zeigt die Adresse mit Port')

  // Ausschalten: es lauscht nichts mehr
  await page.locator('nav [data-nav="settings"]').click()
  await page.locator('[data-section="netzwerk"]').click()
  await page.getByRole('switch', { name: 'SFTP-Server' }).click()
  await page.getByText('aus', { exact: true }).first().waitFor({ timeout: 6000 })
  ok(await fails(connect(good, 'alice', pwAlice)), 'nach dem Ausschalten ist der Port zu')
  ok(errors.filter((e) => !/Failed to load resource|ERR_/.test(e)).length === 0, `keine Konsolenfehler${errors.length ? ': ' + errors.slice(0, 2).join(' | ') : ''}`)
} catch (e) {
  ok(false, `Test abgebrochen: ${e.message.split('\n')[0]}`)
} finally {
  await app.close()
}
const log = readLog(dataDir, 'main') + readLog(dataDir, 'renderer')
ok(!/ ERROR /.test(log), 'Protokolle ohne Fehlerzeilen')
const usersFile = join(dataDir, 'sftp-users.json')
const audit = existsSync(join(dataDir, 'logs', 'sftp-audit.log')) ? readFileSync(join(dataDir, 'logs', 'sftp-audit.log'), 'utf8') : ''
ok(/"kind":"upload"/.test(audit) && /"kind":"login-failed"/.test(audit), 'logs/sftp-audit.log enthält Uploads und Fehlanmeldungen')
ok(!audit.includes((existsSync(usersFile) ? readFileSync(usersFile, 'utf8') : '').match(/scrypt\$[^"]+/)?.[0] ?? 'nix'), 'Passwort-Hashes stehen nicht im Verlauf')
ok(!(existsSync(usersFile) ? readFileSync(usersFile, 'utf8') : '').match(/"passwordHash":"(?!scrypt\$)/), 'Passwörter liegen nur gehasht vor')
ok(existsSync(join(dataDir, 'secrets.json')) && !readFileSync(join(dataDir, 'secrets.json'), 'utf8').includes('OPENSSH PRIVATE KEY'), 'Host-Key liegt nicht im Klartext')
console.log(failures.length ? `\n${failures.length} Prüfung(en) fehlgeschlagen:\n${failures.map((f) => ' - ' + f).join('\n')}` : '\nAlle SFTP-Prüfungen bestanden.')
process.exit(failures.length ? 1 : 0)
