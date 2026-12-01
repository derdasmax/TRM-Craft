import { constants as fsc, promises as fs, type Stats } from 'node:fs'
import type { FileHandle } from 'node:fs/promises'
import { createServer as netServer, type Server as NetServer, type Socket } from 'node:net'
import { randomBytes } from 'node:crypto'
import { posix } from 'node:path'
import { Server, utils, type Connection, type SFTPWrapper } from 'ssh2'
import type { AuditLog } from './audit'
import type { LoginGuard } from './guard'
import type { SftpUserRecord, SftpUsers } from './users'
import { isLoopback, parseProxyHeader } from './proxy'
import { buildGrants, isInsideSafe, normalizeVirtual, parseVirtual, type Target, type VfsGrant } from './vfs'

const { STATUS_CODE: S, OPEN_MODE: M, flagsToString } = utils.sftp

export interface SftpChange { user: string; serverId: string; rel: string; kind: 'write' | 'delete' | 'rename' | 'mkdir' | 'rmdir'; ip: string }
export interface SftpConnectionInfo { id: string; user: string; ip: string; since: string }
export interface SftpDeps {
  users: SftpUsers
  guard: LoginGuard
  audit: AuditLog
  /** Alle Server mit ihrem Ordner. */
  servers: () => { id: string; name: string; dir: string }[]
  /** Host-Key im OpenSSH-Format. */
  hostKey: () => string
  onFileChanged?: (c: SftpChange) => void
  onConnections?: (list: SftpConnectionInfo[]) => void
  maxConnections?: number
  maxPerIp?: number
}

interface FileHandleRec { type: 'file'; fh: FileHandle; target: Extract<Target, { kind: 'server' }>; write: boolean; read: number; written: number }
interface DirHandleRec { type: 'dir'; entries: { filename: string; longname: string; attrs: Attrs }[]; pos: number }
type HandleRec = FileHandleRec | DirHandleRec
interface Attrs { mode: number; uid: number; gid: number; size: number; atime: number; mtime: number }

const DIR_MODE = 0o040755
const FILE_MODE = 0o100644

function toAttrs(st: Stats, write: boolean): Attrs {
  const type = st.isDirectory() ? 0o040000 : 0o100000
  let perm = st.isDirectory() ? 0o755 : 0o644
  if (!write) perm &= ~0o222
  return { mode: type | perm, uid: 0, gid: 0, size: st.isDirectory() ? 4096 : st.size, atime: Math.floor(st.atimeMs / 1000), mtime: Math.floor(st.mtimeMs / 1000) }
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec']
/** Zeile im Stil von `ls -l`, die FileZilla & Co. zur Anzeige lesen. */
function longname(name: string, a: Attrs): string {
  const d = new Date(a.mtime * 1000)
  const isDir = (a.mode & 0o040000) === 0o040000
  const p = [0o400, 0o200, 0o100, 0o040, 0o020, 0o010, 0o004, 0o002, 0o001].map((bit, i) => (a.mode & bit ? 'rwx'[i % 3] : '-')).join('')
  const when = `${MONTHS[d.getUTCMonth()]} ${String(d.getUTCDate()).padStart(2)} ${String(d.getUTCFullYear())}`
  return `${isDir ? 'd' : '-'}${p} 1 trm trm ${String(a.size).padStart(10)} ${when} ${name}`
}

function statusFor(e: unknown): number {
  const code = (e as NodeJS.ErrnoException)?.code
  if (code === 'ENOENT' || code === 'ENOTDIR') return S.NO_SUCH_FILE
  if (code === 'EACCES' || code === 'EPERM' || code === 'EROFS') return S.PERMISSION_DENIED
  return S.FAILURE
}

export class SftpServer {
  private server: Server | null = null
  private net: NetServer | null = null
  private conns = new Map<string, { conn: Connection; info: SftpConnectionInfo }>()
  private _port = 0
  constructor(private readonly d: SftpDeps) {}

  get port() { return this._port }
  get running() { return !!this.server }
  connections(): SftpConnectionInfo[] { return [...this.conns.values()].map((c) => c.info) }
  disconnect(id: string): boolean { const c = this.conns.get(id); if (!c) return false; c.conn.end(); return true }
  disconnectUser(user: string): void { for (const c of this.conns.values()) if (c.info.user === user) c.conn.end() }
  disconnectAll(): void { for (const c of this.conns.values()) c.conn.end() }

  /** Prüft, ob ein Port frei ist. */
  static isPortFree(port: number, host = '0.0.0.0'): Promise<boolean> {
    return new Promise((resolve) => {
      const s = netServer()
      s.once('error', () => resolve(false))
      s.listen(port, host, () => s.close(() => resolve(true)))
    })
  }

  async start(port: number, host = '0.0.0.0'): Promise<void> {
    if (this.server) return
    if (!Number.isInteger(port) || port < 1024 || port > 65535) throw new Error('Der Port muss zwischen 1024 und 65535 liegen.')
    const srv = new Server({ hostKeys: [this.d.hostKey()], ident: 'SSH-2.0-TRM-Craft', algorithms: { serverHostKey: ['ssh-ed25519'] } }, (conn, info) => this.onConnection(conn, info.ip))
    srv.on('error', () => { /* Fehler einzelner Verbindungen dürfen den Server nicht beenden */ })
    // Eigener Listener: Verbindungen von diesem PC (z. B. vom playit-Agenten) dürfen einen PROXY-Kopf mit der echten Absender-Adresse mitbringen.
    const net = netServer({ pauseOnConnect: true }, (socket) => this.accept(srv, socket))
    await new Promise<void>((resolve, reject) => {
      net.once('error', (e: NodeJS.ErrnoException) => reject(e.code === 'EADDRINUSE' ? new Error(`Port ${port} wird schon von einem anderen Programm benutzt. Wähle einen anderen Port.`) : e.code === 'EACCES' ? new Error(`Auf Port ${port} darf die App nicht lauschen.`) : e))
      net.listen(port, host, () => resolve())
    })
    net.on('error', () => { /* ignorieren */ })
    this.server = srv
    this.net = net
    this._port = port
  }

  private accept(srv: Server, socket: Socket) {
    socket.on('error', () => { /* ignorieren */ })
    const hand = (ip?: string) => {
      if (ip) Object.defineProperty(socket, 'remoteAddress', { value: ip, configurable: true })
      socket.resume()
      srv.injectSocket(socket)
    }
    if (!isLoopback(socket.remoteAddress ?? '')) return hand()
    let buf = Buffer.alloc(0)
    let done = false
    const finish = (ip?: string, consumed = 0) => {
      if (done) return
      done = true
      clearTimeout(timer)
      socket.removeListener('data', onData)
      socket.pause()
      const rest = buf.subarray(consumed)
      if (rest.length) socket.unshift(rest)
      hand(ip)
    }
    const onData = (chunk: Buffer) => {
      buf = Buffer.concat([buf, chunk])
      const r = parseProxyHeader(buf)
      if (r === 'need-more') return
      if (r === null) return finish()
      finish(r.ip ?? undefined, r.consumed)
    }
    // Wartet der Client auf unser Banner, kommt nichts: Nach 300 ms gilt die Verbindung als normal.
    const timer = setTimeout(() => finish(), 300)
    socket.on('data', onData)
    socket.resume()
  }

  async stop(): Promise<void> {
    const s = this.server
    const n = this.net
    this.server = null
    this.net = null
    this.disconnectAll()
    if (n) await new Promise<void>((r) => n.close(() => r()))
    void s
  }

  private emitConns() { try { this.d.onConnections?.(this.connections()) } catch { /* ignorieren */ } }

  private onConnection(conn: Connection, ip: string) {
    const id = randomBytes(6).toString('hex')
    const perIp = [...this.conns.values()].filter((c) => c.info.ip === ip).length
    if (this.conns.size >= (this.d.maxConnections ?? 20) || perIp >= (this.d.maxPerIp ?? 5)) { conn.end(); return }
    const info: SftpConnectionInfo = { id, user: '', ip, since: new Date().toISOString() }
    let authed: SftpUserRecord | null = null
    let attempts = 0
    const { audit, guard, users } = this.d

    const succeed = (ctx: { accept: () => void }, u: SftpUserRecord) => {
      guard.success(ip, u.name)
      authed = u
      info.user = u.name
      this.conns.set(id, { conn, info })
      audit.record({ kind: 'login', user: u.name, ip })
      this.emitConns()
      ctx.accept()
    }
    const failed = (ctx: { reject: (m?: ('password' | 'publickey')[], partial?: boolean) => void }, name: string) => {
      guard.fail(ip, name)
      audit.record({ kind: 'login-failed', user: name, ip })
      if (++attempts >= 5) { conn.end(); return }
      ctx.reject(['password', 'publickey'])
    }

    const timeout = setTimeout(() => { if (!authed) conn.end() }, 30_000)
    conn.on('authentication', (ctx) => {
      const name = ctx.username
      if (guard.lockedFor(ip, name) > 0) { audit.record({ kind: 'locked', user: name, ip }); ctx.reject([], false); conn.end(); return }
      if (ctx.method === 'password') {
        users.verifyPassword(name, ctx.password).then((u) => (u ? succeed(ctx, u) : failed(ctx, name)), () => failed(ctx, name))
      } else if (ctx.method === 'publickey') {
        const u = users.get(name)
        const key = u?.enabled ? u.publicKeys.map((k) => utils.parseKey(k)).flatMap((k) => (Array.isArray(k) ? k : [k])).find((k) => !(k instanceof Error) && Buffer.compare(k.getPublicSSH(), ctx.key.data) === 0) : undefined
        if (!u || !key || key instanceof Error) { ctx.reject(['password', 'publickey']); return }
        if (!ctx.signature) { ctx.accept(); return }
        if (key.verify(ctx.blob as Buffer, ctx.signature, ctx.hashAlgo) === true) succeed(ctx, u)
        else failed(ctx, name)
      } else ctx.reject(['password', 'publickey'])
    })
    conn.on('ready', () => {
      clearTimeout(timeout)
      conn.on('session', (accept, reject) => {
        const session = accept()
        session.on('sftp', (acceptSftp) => { if (authed) this.attach(acceptSftp(), authed, ip) })
        // Nur SFTP: keine Shell, kein Befehl, kein Terminal.
        session.on('shell', (_a, r) => r()); session.on('exec', (_a, r) => r()); session.on('pty', (_a, r) => r()); session.on('subsystem', (_a, r) => r())
        void reject
      })
    })
    conn.on('error', () => { /* z. B. Verbindung abgebrochen */ })
    conn.on('close', () => {
      clearTimeout(timeout)
      if (this.conns.delete(id)) { audit.record({ kind: 'logout', user: info.user, ip }); this.emitConns() }
    })
  }

  /** Verteilt die SFTP-Anfragen eines angemeldeten Benutzers. Jeder Pfad läuft durch parseVirtual und isInsideSafe. */
  private attach(sftp: SFTPWrapper, user: SftpUserRecord, ip: string) {
    const all = this.d.servers()
    const grants: VfsGrant[] = buildGrants(user.grants.flatMap((g) => { const s = all.find((x) => x.id === g.serverId); return s ? [{ id: s.id, name: s.name, dir: s.dir, write: g.write }] : [] }))
    const handles = new Map<string, HandleRec>()
    let next = 1
    const newHandle = (rec: HandleRec) => { const h = Buffer.alloc(4); h.writeUInt32BE(next++); handles.set(h.toString('hex'), rec); return h }
    const get = (h: Buffer) => handles.get(h.toString('hex'))
    const { audit } = this.d
    const rec = (kind: Parameters<AuditLog['record']>[0]['kind'], t: Target | null, extra: { bytes?: number; detail?: string } = {}) =>
      audit.record({ kind, user: user.name, ip, serverId: t?.kind === 'server' ? t.grant.id : undefined, path: t?.kind === 'server' ? '/' + t.grant.slug + (t.rel ? '/' + t.rel : '') : undefined, ...extra })
    const changed = (t: Extract<Target, { kind: 'server' }>, kind: SftpChange['kind']) => { try { this.d.onFileChanged?.({ user: user.name, serverId: t.grant.id, rel: t.rel, kind, ip }) } catch { /* ignorieren */ } }

    /** Pfad auflösen und prüfen. Gibt null zurück und beantwortet die Anfrage selbst, wenn der Zugriff nicht erlaubt ist. */
    const resolve = async (reqid: number, path: string, o: { write?: boolean; needServer?: boolean } = {}): Promise<Target | null> => {
      const t = parseVirtual(grants, path)
      if (!t) { sftp.status(reqid, S.NO_SUCH_FILE); return null }
      if (t.kind === 'root') {
        if (o.write || o.needServer) { rec('denied', null, { detail: `Wurzelverzeichnis: ${path}` }); sftp.status(reqid, S.PERMISSION_DENIED); return null }
        return t
      }
      if (o.write && !t.grant.write) { rec('denied', t, { detail: 'nur lesen' }); sftp.status(reqid, S.PERMISSION_DENIED); return null }
      if (!(await isInsideSafe(t.grant, t.rel))) { rec('denied', t, { detail: 'Verknüpfung blockiert' }); sftp.status(reqid, S.PERMISSION_DENIED); return null }
      return t
    }
    const fail = (reqid: number, e: unknown) => sftp.status(reqid, statusFor(e))
    const rootAttrs: Attrs = { mode: DIR_MODE, uid: 0, gid: 0, size: 4096, atime: 0, mtime: Math.floor(Date.now() / 1000) }

    sftp.on('REALPATH', (reqid: number, path: string) => {
      const p = normalizeVirtual(path || '/')
      sftp.name(reqid, [{ filename: p, longname: p, attrs: { mode: DIR_MODE, uid: 0, gid: 0, size: 4096, atime: 0, mtime: 0 } }])
    })
    const stat = async (reqid: number, path: string) => {
      const t = await resolve(reqid, path); if (!t) return
      if (t.kind === 'root') return sftp.attrs(reqid, rootAttrs)
      try { sftp.attrs(reqid, t.rel === '' ? toAttrs(await fs.stat(t.abs), t.grant.write) : toAttrs(await fs.stat(t.abs), t.grant.write)) } catch (e) { fail(reqid, e) }
    }
    sftp.on('STAT', (reqid: number, path: string) => void stat(reqid, path))
    sftp.on('LSTAT', (reqid: number, path: string) => void stat(reqid, path))
    sftp.on('FSTAT', async (reqid: number, h: Buffer) => {
      const r = get(h)
      if (!r || r.type !== 'file') return sftp.status(reqid, S.FAILURE)
      try { sftp.attrs(reqid, toAttrs(await r.fh.stat(), r.target.grant.write)) } catch (e) { fail(reqid, e) }
    })
    sftp.on('OPENDIR', async (reqid: number, path: string) => {
      const t = await resolve(reqid, path); if (!t) return
      try {
        if (t.kind === 'root') {
          const entries = grants.map((g) => ({ filename: g.slug, longname: longname(g.slug, rootAttrs), attrs: rootAttrs }))
          return sftp.handle(reqid, newHandle({ type: 'dir', entries, pos: 0 }))
        }
        const dirents = await fs.readdir(t.abs, { withFileTypes: true })
        const entries: DirHandleRec['entries'] = []
        for (const e of dirents) {
          if (e.isSymbolicLink() || /[:*?"<>|]/.test(e.name)) continue // Verknüpfungen und ungültige Namen bleiben unsichtbar
          try { const a = toAttrs(await fs.stat(posix.join(t.abs, e.name)), t.grant.write); entries.push({ filename: e.name, longname: longname(e.name, a), attrs: a }) } catch { /* verschwunden */ }
        }
        sftp.handle(reqid, newHandle({ type: 'dir', entries, pos: 0 }))
      } catch (e) { fail(reqid, e) }
    })
    sftp.on('READDIR', (reqid: number, h: Buffer) => {
      const r = get(h)
      if (!r || r.type !== 'dir') return sftp.status(reqid, S.FAILURE)
      if (r.pos >= r.entries.length) return sftp.status(reqid, S.EOF)
      const batch = r.entries.slice(r.pos, r.pos + 100)
      r.pos += batch.length
      sftp.name(reqid, batch)
    })
    sftp.on('OPEN', async (reqid: number, filename: string, flags: number) => {
      const writing = (flags & (M.WRITE | M.APPEND | M.CREAT | M.TRUNC)) !== 0
      const t = await resolve(reqid, filename, { write: writing, needServer: true }); if (!t || t.kind !== 'server') return
      try {
        if (t.rel === '') return sftp.status(reqid, S.FAILURE)
        const mode = (flags & M.WRITE) && !(flags & (M.CREAT | M.TRUNC | M.APPEND)) ? 'r+' : flagsToString(flags)
        if (!mode) return sftp.status(reqid, S.FAILURE)
        const st = await fs.stat(t.abs).catch(() => null)
        if (st?.isDirectory()) return sftp.status(reqid, S.FAILURE)
        const fh = await fs.open(t.abs, mode)
        sftp.handle(reqid, newHandle({ type: 'file', fh, target: t, write: writing, read: 0, written: 0 }))
      } catch (e) { fail(reqid, e) }
    })
    sftp.on('READ', async (reqid: number, h: Buffer, offset: number, length: number) => {
      const r = get(h)
      if (!r || r.type !== 'file') return sftp.status(reqid, S.FAILURE)
      try {
        const buf = Buffer.allocUnsafe(Math.min(length, 262144))
        const { bytesRead } = await r.fh.read(buf, 0, buf.length, offset)
        if (bytesRead === 0) return sftp.status(reqid, S.EOF)
        r.read += bytesRead
        sftp.data(reqid, buf.subarray(0, bytesRead))
      } catch (e) { fail(reqid, e) }
    })
    sftp.on('WRITE', async (reqid: number, h: Buffer, offset: number, data: Buffer) => {
      const r = get(h)
      if (!r || r.type !== 'file' || !r.write) return sftp.status(reqid, S.PERMISSION_DENIED)
      try { await r.fh.write(data, 0, data.length, offset); r.written += data.length; sftp.status(reqid, S.OK) } catch (e) { fail(reqid, e) }
    })
    sftp.on('FSETSTAT', async (reqid: number, h: Buffer, attrs: { atime?: number; mtime?: number }) => {
      const r = get(h)
      if (!r || r.type !== 'file' || !r.write) return sftp.status(reqid, S.PERMISSION_DENIED)
      try { if (attrs.mtime !== undefined) await r.fh.utimes(attrs.atime ?? attrs.mtime, attrs.mtime); sftp.status(reqid, S.OK) } catch (e) { fail(reqid, e) }
    })
    sftp.on('SETSTAT', async (reqid: number, path: string, attrs: { atime?: number; mtime?: number }) => {
      const t = await resolve(reqid, path, { write: true, needServer: true }); if (!t || t.kind !== 'server') return
      try { if (attrs.mtime !== undefined) await fs.utimes(t.abs, attrs.atime ?? attrs.mtime, attrs.mtime); sftp.status(reqid, S.OK) } catch (e) { fail(reqid, e) }
    })
    sftp.on('CLOSE', async (reqid: number, h: Buffer) => {
      const r = get(h)
      handles.delete(h.toString('hex'))
      if (!r) return sftp.status(reqid, S.FAILURE)
      if (r.type === 'file') {
        await r.fh.close().catch(() => {})
        if (r.written > 0 || (r.write && r.read === 0)) { rec('upload', r.target, { bytes: r.written }); changed(r.target, 'write') }
        else if (r.read > 0) rec('download', r.target, { bytes: r.read })
      }
      sftp.status(reqid, S.OK)
    })
    sftp.on('REMOVE', async (reqid: number, path: string) => {
      const t = await resolve(reqid, path, { write: true, needServer: true }); if (!t || t.kind !== 'server') return
      if (t.rel === '') return sftp.status(reqid, S.PERMISSION_DENIED)
      try { const st = await fs.lstat(t.abs); if (st.isDirectory()) return sftp.status(reqid, S.FAILURE); await fs.unlink(t.abs); rec('delete', t); changed(t, 'delete'); sftp.status(reqid, S.OK) } catch (e) { fail(reqid, e) }
    })
    sftp.on('RMDIR', async (reqid: number, path: string) => {
      const t = await resolve(reqid, path, { write: true, needServer: true }); if (!t || t.kind !== 'server') return
      if (t.rel === '') return sftp.status(reqid, S.PERMISSION_DENIED) // Der Server-Ordner selbst bleibt immer erhalten.
      try { await fs.rmdir(t.abs); rec('rmdir', t); changed(t, 'rmdir'); sftp.status(reqid, S.OK) } catch (e) { fail(reqid, e) }
    })
    sftp.on('MKDIR', async (reqid: number, path: string) => {
      const t = await resolve(reqid, path, { write: true, needServer: true }); if (!t || t.kind !== 'server') return
      try { await fs.mkdir(t.abs); rec('mkdir', t); changed(t, 'mkdir'); sftp.status(reqid, S.OK) } catch (e) { fail(reqid, e) }
    })
    const rename = async (reqid: number, from: string, to: string, overwrite: boolean) => {
      const a = await resolve(reqid, from, { write: true, needServer: true }); if (!a || a.kind !== 'server') return
      const b = await resolve(reqid, to, { write: true, needServer: true }); if (!b || b.kind !== 'server') return
      if (a.rel === '' || b.rel === '') return sftp.status(reqid, S.PERMISSION_DENIED)
      try {
        if (!overwrite && (await fs.lstat(b.abs).then(() => true, () => false))) return sftp.status(reqid, S.FAILURE)
        await fs.rename(a.abs, b.abs)
        rec('rename', a, { detail: `→ /${b.grant.slug}/${b.rel}` }); changed(b, 'rename'); sftp.status(reqid, S.OK)
      } catch (e) { fail(reqid, e) }
    }
    sftp.on('RENAME', (reqid: number, from: string, to: string) => void rename(reqid, from, to, false))
    sftp.on('EXTENDED', (reqid: number, name: string, data: { from?: string; to?: string } | Buffer) => {
      if (name === 'posix-rename@openssh.com' && !Buffer.isBuffer(data) && data.from && data.to) return void rename(reqid, data.from, data.to, true)
      sftp.status(reqid, S.OP_UNSUPPORTED)
    })
    // Verknüpfungen gibt es hier nicht: Anlegen ist verboten, Lesen liefert nichts.
    sftp.on('SYMLINK', (reqid: number) => { rec('denied', null, { detail: 'Symlink anlegen' }); sftp.status(reqid, S.PERMISSION_DENIED) })
    sftp.on('READLINK', (reqid: number) => sftp.status(reqid, S.OP_UNSUPPORTED))
    sftp.on('close', () => { for (const r of handles.values()) if (r.type === 'file') void r.fh.close().catch(() => {}); handles.clear() })
    void FILE_MODE; void fsc
  }
}
