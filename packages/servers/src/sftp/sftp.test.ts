import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { createServer, Socket } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { Client, utils, type SFTPWrapper } from 'ssh2'
import { afterAll, beforeAll, describe, expect, it } from 'vitest'
import { AuditLog, fingerprint, generateHostKey, generatePassword, LoginGuard, SftpServer, SftpUsers, type SftpChange } from './index'

const PW = 'Correct-Horse-9'
let dir: string, port: number, srv: SftpServer, users: SftpUsers, audit: AuditLog, guard: LoginGuard
let now = 1_000_000
const changes: SftpChange[] = []
const hostKey = generateHostKey()

const freePort = () => new Promise<number>((res) => { const s = createServer(); s.listen(0, '127.0.0.1', () => { const p = (s.address() as { port: number }).port; s.close(() => res(p)) }) })

interface Conn { client: Client; sftp: SFTPWrapper }
function connect(username: string, opt: { password?: string; privateKey?: string } = { password: PW }): Promise<Conn> {
  return new Promise((resolve, reject) => {
    const client = new Client()
    client.on('ready', () => client.sftp((e, sftp) => (e ? reject(e) : resolve({ client, sftp })))).on('error', reject).on('close', () => reject(new Error('Verbindung geschlossen')))
    client.connect({ host: '127.0.0.1', port, username, ...opt, readyTimeout: 5000 })
  })
}
const p = <T,>(fn: (cb: (e: Error | null | undefined, v?: T) => void) => void) => new Promise<T>((res, rej) => fn((e, v) => (e ? rej(e) : res(v as T))))
const ls = (c: Conn, path: string) => p<{ filename: string }[]>((cb) => c.sftp.readdir(path, cb as never)).then((l) => l.map((x) => x.filename).sort())
const put = (c: Conn, path: string, data: string) => p<void>((cb) => c.sftp.writeFile(path, data, cb as never))
const get = (c: Conn, path: string) => p<Buffer>((cb) => c.sftp.readFile(path, cb as never))

beforeAll(async () => {
  dir = mkdtempSync(join(tmpdir(), 'trm-sftp-'))
  for (const n of ['A', 'B']) mkdirSync(join(dir, n, 'plugins'), { recursive: true })
  writeFileSync(join(dir, 'A', 'server.properties'), 'motd=Hallo\n')
  writeFileSync(join(dir, 'B', 'geheim.txt'), 'nicht für alice')
  writeFileSync(join(dir, 'outside.txt'), 'außerhalb')
  users = new SftpUsers(join(dir, 'users.json'))
  await users.create({ name: 'alice', password: PW, grants: [{ serverId: 'a', write: true }] })
  await users.create({ name: 'bob', password: PW, grants: [{ serverId: 'a', write: false }] })
  await users.create({ name: 'carol', password: PW, grants: [{ serverId: 'b', write: true }] })
  audit = new AuditLog(join(dir, 'audit.log'))
  guard = new LoginGuard(() => now)
  srv = new SftpServer({ users, guard, audit, hostKey: () => hostKey, servers: () => [{ id: 'a', name: 'A', dir: join(dir, 'A') }, { id: 'b', name: 'B', dir: join(dir, 'B') }], onFileChanged: (c) => changes.push(c) })
  port = await freePort()
  await srv.start(port, '127.0.0.1')
})
afterAll(async () => { await srv.stop(); rmSync(dir, { recursive: true, force: true }) })

describe('SFTP-Server: Anmeldung', () => {
  it('zeigt den Fingerprint des Host-Keys, den auch der Client sieht', async () => {
    const seen = await new Promise<string>((resolve, reject) => {
      const c = new Client()
      c.on('ready', () => { c.end() }).on('error', reject)
      c.connect({ host: '127.0.0.1', port, username: 'alice', password: PW, hostVerifier: (k: Buffer) => { resolve('SHA256:' + createHash('sha256').update(k).digest('base64').replace(/=+$/, '')); return true } })
    })
    expect(seen).toBe(fingerprint(hostKey))
  })
  it('lehnt ein falsches Passwort und einen unbekannten Benutzer ab', async () => {
    await expect(connect('alice', { password: 'falsches-Passwort-1' })).rejects.toThrow()
    await expect(connect('niemand', { password: PW })).rejects.toThrow()
    expect(audit.recent().some((e) => e.kind === 'login-failed' && e.user === 'alice')).toBe(true)
  })
  it('nimmt ein richtiges Passwort an und protokolliert es', async () => {
    const c = await connect('alice'); c.client.end()
    expect(audit.recent().some((e) => e.kind === 'login' && e.user === 'alice')).toBe(true)
  })
  it('erlaubt keine Shell und keine Befehle (nur SFTP)', async () => {
    const c = await connect('alice')
    await expect(new Promise((res, rej) => c.client.exec('ls', (e, s) => (e ? rej(e) : res(s))))).rejects.toThrow()
    await expect(new Promise((res, rej) => c.client.shell((e, s) => (e ? rej(e) : res(s))))).rejects.toThrow()
    c.client.end()
  })
  it('meldet sich mit SSH-Schlüssel an', async () => {
    const kp = utils.generateKeyPairSync('ed25519')
    await users.create({ name: 'keyuser', publicKey: kp.public, grants: [{ serverId: 'a', write: false }] })
    const c = await connect('keyuser', { privateKey: kp.private })
    expect(await ls(c, '/')).toEqual(['A']); c.client.end()
    const other = utils.generateKeyPairSync('ed25519')
    await expect(connect('keyuser', { privateKey: other.private })).rejects.toThrow()
  })
})

describe('SFTP-Server: Dateien', () => {
  it('Benutzer sieht nur seine erlaubten Server', async () => {
    const a = await connect('alice'); expect(await ls(a, '/')).toEqual(['A']); a.client.end()
    const c = await connect('carol'); expect(await ls(c, '/')).toEqual(['B']); c.client.end()
  })
  it('listet, lädt hoch, lädt herunter, benennt um und löscht', async () => {
    const c = await connect('alice')
    expect(await ls(c, '/A')).toEqual(['plugins', 'server.properties'])
    await put(c, '/A/plugins/test.jar', 'JAR-INHALT')
    expect(readFileSync(join(dir, 'A', 'plugins', 'test.jar'), 'utf8')).toBe('JAR-INHALT')
    expect((await get(c, '/A/plugins/test.jar')).toString()).toBe('JAR-INHALT')
    await p<void>((cb) => c.sftp.rename('/A/plugins/test.jar', '/A/plugins/neu.jar', cb as never))
    expect(await ls(c, '/A/plugins')).toEqual(['neu.jar'])
    await p<void>((cb) => c.sftp.mkdir('/A/ordner', cb as never))
    await p<void>((cb) => c.sftp.rmdir('/A/ordner', cb as never))
    await p<void>((cb) => c.sftp.unlink('/A/plugins/neu.jar', cb as never))
    expect(existsSync(join(dir, 'A', 'plugins', 'neu.jar'))).toBe(false)
    c.client.end()
  })
  it('benennt nicht über eine vorhandene Datei hinweg um (wie bei OpenSSH)', async () => {
    const c = await connect('alice')
    await put(c, '/A/x1.txt', '1'); await put(c, '/A/x2.txt', '2')
    await expect(p<void>((cb) => c.sftp.rename('/A/x1.txt', '/A/x2.txt', cb as never))).rejects.toThrow()
    expect(readFileSync(join(dir, 'A', 'x2.txt'), 'utf8')).toBe('2')
    c.client.end()
  })
  it('meldet Änderungen an die App (für Mod-Erkennung und Neustart-Hinweis)', async () => {
    const c = await connect('alice')
    changes.length = 0
    await put(c, '/A/plugins/mod.jar', 'x')
    expect(changes.some((x) => x.serverId === 'a' && x.rel === 'plugins/mod.jar' && x.kind === 'write')).toBe(true)
    expect(audit.recent().some((e) => e.kind === 'upload' && e.path === '/A/plugins/mod.jar' && e.ip === '127.0.0.1')).toBe(true)
    c.client.end()
  })
})

describe('SFTP-Server: Sicherheit', () => {
  it('Ausbruch mit ../ scheitert', async () => {
    const c = await connect('alice')
    await expect(ls(c, '/A/..')).resolves.toEqual(['A']) // bleibt im virtuellen Wurzelverzeichnis
    await expect(ls(c, '/A/../B')).rejects.toThrow()
    await expect(get(c, '/A/../B/geheim.txt')).rejects.toThrow()
    await expect(get(c, '/A/../../outside.txt')).rejects.toThrow()
    await expect(get(c, '/../../../../etc/passwd')).rejects.toThrow()
    await expect(get(c, '/B/geheim.txt')).rejects.toThrow()
    await expect(put(c, '/../outside.txt', 'x')).rejects.toThrow()
    expect(readFileSync(join(dir, 'outside.txt'), 'utf8')).toBe('außerhalb')
    c.client.end()
  })
  it('blockiert Windows-Tricks (Alternate Data Streams, Rückwärts-Schrägstrich)', async () => {
    const c = await connect('alice')
    await expect(get(c, '/A/server.properties:stream')).rejects.toThrow()
    await expect(get(c, '/A\\..\\B\\geheim.txt')).rejects.toThrow()
    await expect(put(c, '/A/con.', 'x')).rejects.toThrow()
    c.client.end()
  })
  it('blockiert Symlinks, die aus dem Server-Ordner zeigen', async () => {
    try { symlinkSync(join(dir, 'outside.txt'), join(dir, 'A', 'link.txt')); symlinkSync(join(dir, 'B'), join(dir, 'A', 'linkdir'), 'dir') } catch { return /* ohne Rechte (Windows) nicht prüfbar */ }
    const c = await connect('alice')
    expect(await ls(c, '/A')).not.toContain('link.txt')
    await expect(get(c, '/A/link.txt')).rejects.toThrow()
    await expect(ls(c, '/A/linkdir')).rejects.toThrow()
    await expect(get(c, '/A/linkdir/geheim.txt')).rejects.toThrow()
    await expect(p<void>((cb) => c.sftp.symlink('/etc/passwd', '/A/neu', cb as never))).rejects.toThrow()
    c.client.end()
  })
  it('Nur-Lesen-Benutzer darf lesen, aber nichts ändern', async () => {
    const c = await connect('bob')
    expect((await get(c, '/A/server.properties')).toString()).toContain('motd')
    await expect(put(c, '/A/neu.txt', 'x')).rejects.toThrow()
    await expect(put(c, '/A/server.properties', 'kaputt')).rejects.toThrow()
    await expect(p<void>((cb) => c.sftp.unlink('/A/server.properties', cb as never))).rejects.toThrow()
    await expect(p<void>((cb) => c.sftp.mkdir('/A/neu', cb as never))).rejects.toThrow()
    await expect(p<void>((cb) => c.sftp.rename('/A/server.properties', '/A/x', cb as never))).rejects.toThrow()
    expect(readFileSync(join(dir, 'A', 'server.properties'), 'utf8')).toBe('motd=Hallo\n')
    expect(audit.recent().some((e) => e.kind === 'denied' && e.user === 'bob')).toBe(true)
    c.client.end()
  })
  it('der Server-Ordner selbst kann nicht gelöscht oder umbenannt werden', async () => {
    const c = await connect('alice')
    await expect(p<void>((cb) => c.sftp.rmdir('/A', cb as never))).rejects.toThrow()
    await expect(p<void>((cb) => c.sftp.rename('/A', '/Z', cb as never))).rejects.toThrow()
    await expect(p<void>((cb) => c.sftp.mkdir('/neu', cb as never))).rejects.toThrow()
    expect(existsSync(join(dir, 'A'))).toBe(true)
    c.client.end()
  })
  it('sperrt nach 5 Fehlversuchen für 15 Minuten und gibt dann wieder frei', { timeout: 30_000 }, async () => {
    for (let i = 0; i < 5; i++) await connect('carol', { password: 'falsch-falsch-1' }).catch(() => {})
    await expect(connect('carol')).rejects.toThrow() // richtiges Passwort, aber gesperrt
    expect(audit.recent().some((e) => e.kind === 'locked' && e.user === 'carol')).toBe(true)
    now += 16 * 60_000
    const c = await connect('carol'); expect(await ls(c, '/')).toEqual(['B']); c.client.end()
  })
  it('„Trennen“ beendet eine laufende Verbindung', async () => {
    const c = await connect('alice')
    const info = srv.connections().find((x) => x.user === 'alice')!
    expect(info.ip).toBe('127.0.0.1')
    const closed = new Promise<void>((res) => c.client.on('close', () => res()))
    expect(srv.disconnect(info.id)).toBe(true)
    await closed
  })
  it('erkennt einen belegten Port mit verständlicher Meldung', async () => {
    const other = new SftpServer({ users, guard, audit, hostKey: () => hostKey, servers: () => [] })
    await expect(other.start(port, '127.0.0.1')).rejects.toThrow(/schon von einem anderen Programm/)
    expect(await SftpServer.isPortFree(port, '127.0.0.1')).toBe(false)
  })
})

describe('SFTP-Server: Tunnel (PROXY-Protokoll)', () => {
  const viaProxy = (header: string | Buffer, user = 'alice') => new Promise<void>((resolve, reject) => {
    const sock = new Socket()
    sock.connect(port, '127.0.0.1', () => {
      sock.write(header)
      const client = new Client()
      client.on('ready', () => { client.end(); resolve() }).on('error', reject)
      client.connect({ sock, username: user, password: PW, readyTimeout: 5000 })
    })
  })
  it('übernimmt die echte Absender-Adresse aus dem PROXY-Kopf (v1) für Verlauf und Sperre', async () => {
    await viaProxy('PROXY TCP4 203.0.113.9 10.0.0.1 51000 2022\r\n')
    expect(audit.recent().some((e) => e.kind === 'login' && e.ip === '203.0.113.9')).toBe(true)
  })
  it('versteht auch den binären PROXY-Kopf (v2)', async () => {
    const sig = Buffer.from([0x0d, 0x0a, 0x0d, 0x0a, 0x00, 0x0d, 0x0a, 0x51, 0x55, 0x49, 0x54, 0x0a, 0x21, 0x11, 0x00, 0x0c])
    await viaProxy(Buffer.concat([sig, Buffer.from([198, 51, 100, 7, 10, 0, 0, 1, 0xc3, 0x50, 0x07, 0xe6])]))
    expect(audit.recent().some((e) => e.kind === 'login' && e.ip === '198.51.100.7')).toBe(true)
  })
  it('Sperre gilt je echter Adresse: Ein Angreifer sperrt nicht alle anderen aus', { timeout: 30_000 }, async () => {
    const bad = (ip: string) => new Promise<void>((res) => { const sock = new Socket(); sock.connect(port, '127.0.0.1', () => { sock.write(`PROXY TCP4 ${ip} 10.0.0.1 51000 2022\r\n`); const c = new Client(); c.on('error', () => res()).on('ready', () => res()); c.connect({ sock, username: 'bob', password: 'falsch-falsch-9', readyTimeout: 5000 }) }) })
    for (let i = 0; i < 5; i++) await bad('192.0.2.66')
    expect(guard.lockedFor('192.0.2.66', 'niemand')).toBeGreaterThan(0)
    expect(guard.lockedFor('192.0.2.77', 'niemand')).toBe(0)
  })
})

describe('SFTP-Benutzer', () => {
  it('verlangt ein ausreichend langes Passwort und speichert nie Klartext', async () => {
    await expect(users.create({ name: 'kurz', password: 'abc', grants: [] })).rejects.toThrow(/mindestens 12/)
    expect(readFileSync(join(dir, 'users.json'), 'utf8')).not.toContain(PW)
    expect(readFileSync(join(dir, 'users.json'), 'utf8')).toContain('scrypt$')
    expect(JSON.stringify(users.list())).not.toContain('scrypt')
  })
  it('lehnt ungültige Namen und private Schlüssel ab', async () => {
    await expect(users.create({ name: '../x', password: PW, grants: [] })).rejects.toThrow(/Benutzername/)
    await expect(users.create({ name: 'pk', publicKey: utils.generateKeyPairSync('ed25519').private, grants: [] })).rejects.toThrow(/PRIVATER/)
  })
  it('Passwort-Generator liefert starke Passwörter', () => {
    const a = generatePassword(), b = generatePassword()
    expect(a.length).toBeGreaterThanOrEqual(20); expect(a).not.toBe(b); expect(a).not.toMatch(/[0OlI1]/)
  })
})
