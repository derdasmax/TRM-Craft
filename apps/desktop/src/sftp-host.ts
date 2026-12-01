import { join } from 'node:path'
import type { Settings, SftpAccess, SftpAddress, SftpChangeEvent, SftpStatus, TailscaleInfo } from '@trm/core'
import { AuditLog, detectTailscale, fingerprint, generateHostKey, generatePassword, LoginGuard, localIps, SftpServer, SftpUsers, type SftpChange } from '@trm/servers'
import type { SecretStore } from './secrets'
import { writeLog } from './logger'

export interface SftpHostDeps {
  dir: string
  settings: () => Settings
  patchSettings: (p: { sftp: Partial<Settings['sftp']> }) => Settings
  secrets: () => SecretStore
  servers: () => { id: string; name: string; dir: string; status: string }[]
  emit: (event: 'sftp.status' | 'sftp.change', payload: unknown) => void
  /** Wird aufgerufen, wenn per SFTP eine Mod/ein Plugin hochgeladen wurde (Sicherheitscheck). */
  onModUploaded?: (serverId: string, file: string) => void
  /** Nur für Tests. */
  tailscale?: () => Promise<TailscaleInfo>
}

const CONFIG_FILE = /^(server\.properties|bukkit\.yml|spigot\.yml|paper(-global|-world-defaults)?\.yml|ops\.json|whitelist\.json|eula\.txt|config\/.+|.+\.(ya?ml|toml))$/i
const MOD_JAR = /^(mods|plugins)\/[^/]+\.jar$/i

/** Verbindet den SFTP-Server mit den Einstellungen, dem Schlüsselspeicher und der Oberfläche. */
export class SftpHost {
  readonly users: SftpUsers
  readonly audit: AuditLog
  private readonly guard = new LoginGuard()
  private readonly server: SftpServer
  private error: string | undefined
  private ts: { at: number; info: TailscaleInfo } | null = null
  private statusTimer: ReturnType<typeof setTimeout> | null = null

  constructor(private readonly d: SftpHostDeps) {
    this.users = new SftpUsers(join(d.dir, 'sftp-users.json'))
    this.audit = new AuditLog(join(d.dir, 'logs', 'sftp-audit.log'))
    this.server = new SftpServer({
      users: this.users, guard: this.guard, audit: this.audit,
      hostKey: () => this.hostKey(),
      servers: () => d.servers(),
      onFileChanged: (c) => this.onChange(c),
      onConnections: () => this.pushStatus(),
    })
  }

  /** Host-Key: beim ersten Start erzeugt und verschlüsselt im Windows-Schlüsselspeicher (DPAPI) abgelegt. Nie als Klartextdatei. */
  private hostKey(): string {
    const s = this.d.secrets()
    const have = s.get('sftp-hostkey')
    if (have) return have.endsWith('\n') ? have : have + '\n'
    const fresh = generateHostKey()
    s.set('sftp-hostkey', fresh)
    writeLog('main', 'INFO', 'SFTP: neuer Host-Key erzeugt')
    return fresh
  }

  /** Startet oder stoppt den Server passend zu den Einstellungen. */
  async apply(): Promise<void> {
    const cfg = this.d.settings().sftp
    this.error = undefined
    try {
      if (cfg.enabled && (!this.server.running || this.server.port !== cfg.port)) { await this.server.stop(); await this.server.start(cfg.port); writeLog('main', 'INFO', `SFTP-Server läuft auf Port ${cfg.port}`) }
      else if (!cfg.enabled && this.server.running) { await this.server.stop(); writeLog('main', 'INFO', 'SFTP-Server gestoppt') }
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e)
      writeLog('main', 'WARN', `SFTP-Server konnte nicht starten: ${this.error}`)
    }
    this.pushStatus()
  }

  get running(): boolean { return this.server.running }
  get lastError(): string | undefined { return this.error }

  async shutdown(): Promise<void> { await this.server.stop() }

  private onChange(c: SftpChange): void {
    const s = this.d.servers().find((x) => x.id === c.serverId)
    if (!s) return
    const running = ['running', 'starting'].includes(s.status)
    const isMod = c.kind === 'write' && MOD_JAR.test(c.rel)
    const needsRestart = running && c.kind === 'write' && (isMod || CONFIG_FILE.test(c.rel))
    const ev: SftpChangeEvent = { serverId: c.serverId, serverName: s.name, rel: c.rel, kind: c.kind, user: c.user, running, isMod, needsRestart }
    this.d.emit('sftp.change', ev)
    if (isMod) { try { this.d.onModUploaded?.(c.serverId, c.rel.split('/').pop()!) } catch { /* ignorieren */ } }
  }

  async tailscale(force = false): Promise<TailscaleInfo> {
    if (!force && this.ts && Date.now() - this.ts.at < 30_000) return this.ts.info
    const info = await (this.d.tailscale ?? detectTailscale)()
    this.ts = { at: Date.now(), info }
    return info
  }

  async status(): Promise<SftpStatus> {
    const cfg = this.d.settings().sftp
    const tailscale = await this.tailscale()
    let fp: string | undefined
    try { if (cfg.enabled || this.d.secrets().get('sftp-hostkey')) fp = fingerprint(this.hostKey()) } catch { /* Schlüsselspeicher nicht verfügbar */ }
    const addresses: SftpAddress[] = []
    for (const ip of localIps().slice(0, 3)) addresses.push({ kind: 'local', label: 'Heimnetz', host: ip, port: cfg.port, note: 'Nur im selben WLAN oder Netzwerk erreichbar.' })
    if (tailscale.running) addresses.push({ kind: 'tailscale', label: 'Tailscale', host: tailscale.dnsName ?? tailscale.ips[0]!, port: cfg.port, note: 'Auf deinem Handy oder Laptop muss Tailscale mit demselben Konto laufen.' })
    return { enabled: cfg.enabled, running: this.server.running, port: cfg.port, access: cfg.access, error: this.error, fingerprint: fp, connections: this.server.connections(), users: this.users.list(), addresses, tailscale }
  }

  pushStatus(): void {
    if (this.statusTimer) return
    this.statusTimer = setTimeout(() => { this.statusTimer = null; void this.status().then((s) => this.d.emit('sftp.status', s)).catch(() => {}) }, 150)
  }

  setAccess(access: SftpAccess): void { this.d.patchSettings({ sftp: { access } }) }
  disconnect(id: string): void { this.server.disconnect(id); this.pushStatus() }
  generatePassword(): string { return generatePassword() }
  dropServer(id: string): void { this.users.dropServer(id) }
  kick(user: string): void { this.server.disconnectUser(user) }
}
