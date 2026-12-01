import { randomBytes, randomInt, scrypt, timingSafeEqual } from 'node:crypto'
import { existsSync, readFileSync, renameSync, writeFileSync } from 'node:fs'
import { utils } from 'ssh2'

export const MIN_PASSWORD = 12
const N = 16384, R = 8, P = 1, KEYLEN = 64

export interface SftpGrant { serverId: string; write: boolean }
export interface SftpUserRecord { name: string; passwordHash?: string; publicKeys: string[]; grants: SftpGrant[]; enabled: boolean; createdAt: string }
/** Das, was die Oberfläche sieht: nie der Passwort-Hash. */
export interface SftpUserView { name: string; hasPassword: boolean; keyCount: number; grants: SftpGrant[]; enabled: boolean; createdAt: string }

const NAME = /^[a-z0-9][a-z0-9._-]{1,31}$/

function derive(password: string, salt: Buffer): Promise<Buffer> {
  return new Promise((resolve, reject) => scrypt(password.normalize('NFKC'), salt, KEYLEN, { N, r: R, p: P }, (e, k) => (e ? reject(e) : resolve(k))))
}

/** Passwort-Hash mit scrypt (speicherintensiv, im Node-Kern enthalten): „scrypt$N$r$p$salt$hash“. */
export async function hashPassword(password: string): Promise<string> {
  const salt = randomBytes(16)
  return `scrypt$${N}$${R}$${P}$${salt.toString('base64')}$${(await derive(password, salt)).toString('base64')}`
}

export async function verifyHash(password: string, stored: string): Promise<boolean> {
  const [alg, n, r, p, saltB64, hashB64] = stored.split('$')
  if (alg !== 'scrypt' || Number(n) !== N || Number(r) !== R || Number(p) !== P || !saltB64 || !hashB64) return false
  const expected = Buffer.from(hashB64, 'base64')
  const actual = await derive(password, Buffer.from(saltB64, 'base64'))
  return expected.length === actual.length && timingSafeEqual(expected, actual)
}

/** Zufälliges Passwort ohne verwechselbare Zeichen (kein 0/O, 1/l/I). */
export function generatePassword(length = 20): string {
  const alphabet = 'abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789-_'
  return Array.from({ length: Math.max(MIN_PASSWORD, length) }, () => alphabet[randomInt(alphabet.length)]).join('')
}

export function checkPassword(pw: string): string | null {
  if (pw.length < MIN_PASSWORD) return `Das Passwort braucht mindestens ${MIN_PASSWORD} Zeichen.`
  if (pw.length > 128) return 'Das Passwort ist zu lang (höchstens 128 Zeichen).'
  if (/^(.)\1+$/.test(pw)) return 'Das Passwort ist zu einfach.'
  return null
}

/** Prüft einen öffentlichen SSH-Schlüssel („ssh-ed25519 AAAA… kommentar“). Private Schlüssel werden abgelehnt. */
export function checkPublicKey(line: string): string | null {
  const k = utils.parseKey(line.trim())
  if (k instanceof Error) return 'Das ist kein gültiger öffentlicher SSH-Schlüssel.'
  if (k.isPrivateKey()) return 'Das ist ein PRIVATER Schlüssel. Trage nur den öffentlichen Schlüssel (.pub) ein.'
  return null
}

const DUMMY = scryptDummy()
function scryptDummy() { return `scrypt$${N}$${R}$${P}$${Buffer.alloc(16).toString('base64')}$${Buffer.alloc(KEYLEN).toString('base64')}` }

/** Benutzer des SFTP-Servers. Datei: sftp-users.json im Datenordner. */
export class SftpUsers {
  private users: SftpUserRecord[] = []
  constructor(private readonly file: string) {
    try { if (existsSync(file)) this.users = (JSON.parse(readFileSync(file, 'utf8')) as { users?: SftpUserRecord[] }).users ?? [] } catch { this.users = [] }
  }

  private persist() {
    const tmp = `${this.file}.tmp`
    writeFileSync(tmp, JSON.stringify({ users: this.users }, null, 2), { mode: 0o600 })
    renameSync(tmp, this.file)
  }

  private static view(u: SftpUserRecord): SftpUserView { return { name: u.name, hasPassword: !!u.passwordHash, keyCount: u.publicKeys.length, grants: u.grants, enabled: u.enabled, createdAt: u.createdAt } }
  list(): SftpUserView[] { return this.users.map(SftpUsers.view) }
  get(name: string): SftpUserRecord | undefined { return this.users.find((u) => u.name === name.toLowerCase()) }

  async create(input: { name: string; password?: string; publicKey?: string; grants: SftpGrant[] }): Promise<SftpUserView> {
    const name = input.name.trim().toLowerCase()
    if (!NAME.test(name)) throw new Error('Benutzername: 2 bis 32 Zeichen, Kleinbuchstaben, Ziffern, Punkt, Strich oder Unterstrich.')
    if (this.get(name)) throw new Error('Diesen Benutzer gibt es schon.')
    if (!input.password && !input.publicKey) throw new Error('Vergib ein Passwort oder trage einen öffentlichen Schlüssel ein.')
    if (input.password) { const e = checkPassword(input.password); if (e) throw new Error(e) }
    if (input.publicKey) { const e = checkPublicKey(input.publicKey); if (e) throw new Error(e) }
    const rec: SftpUserRecord = {
      name, publicKeys: input.publicKey ? [input.publicKey.trim()] : [], enabled: true, createdAt: new Date().toISOString(),
      grants: input.grants.map((g) => ({ serverId: g.serverId, write: !!g.write })),
      ...(input.password ? { passwordHash: await hashPassword(input.password) } : {}),
    }
    this.users.push(rec)
    this.persist()
    return SftpUsers.view(rec)
  }

  async update(name: string, patch: { password?: string; addPublicKey?: string; clearKeys?: boolean; grants?: SftpGrant[]; enabled?: boolean }): Promise<SftpUserView> {
    const u = this.get(name)
    if (!u) throw new Error('Benutzer nicht gefunden.')
    if (patch.password !== undefined) { const e = checkPassword(patch.password); if (e) throw new Error(e); u.passwordHash = await hashPassword(patch.password) }
    if (patch.clearKeys) u.publicKeys = []
    if (patch.addPublicKey) { const e = checkPublicKey(patch.addPublicKey); if (e) throw new Error(e); u.publicKeys.push(patch.addPublicKey.trim()) }
    if (patch.grants) u.grants = patch.grants.map((g) => ({ serverId: g.serverId, write: !!g.write }))
    if (patch.enabled !== undefined) u.enabled = patch.enabled
    this.persist()
    return SftpUsers.view(u)
  }

  remove(name: string): void {
    this.users = this.users.filter((u) => u.name !== name.toLowerCase())
    this.persist()
  }

  /** Prüft das Passwort. Auch bei unbekanntem Benutzer wird gerechnet, damit man Namen nicht an der Antwortzeit erkennt. */
  async verifyPassword(name: string, password: string): Promise<SftpUserRecord | null> {
    const u = this.get(name)
    const ok = await verifyHash(password, u?.passwordHash ?? DUMMY)
    return u && u.enabled && u.passwordHash && ok ? u : null
  }

  /** Server aus den Freigaben entfernen, wenn ein Server gelöscht wurde. */
  dropServer(serverId: string): void {
    let changed = false
    for (const u of this.users) { const n = u.grants.length; u.grants = u.grants.filter((g) => g.serverId !== serverId); if (u.grants.length !== n) changed = true }
    if (changed) this.persist()
  }
}
