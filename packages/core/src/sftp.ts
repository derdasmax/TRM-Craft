/** Typen für den eingebauten SFTP-Server (Oberfläche und Hauptprozess). */
export interface SftpGrantView { serverId: string; write: boolean }
export interface SftpUserView { name: string; hasPassword: boolean; keyCount: number; grants: SftpGrantView[]; enabled: boolean; createdAt: string }
export interface SftpConnectionView { id: string; user: string; ip: string; since: string }
export type SftpAuditKind = 'login' | 'login-failed' | 'locked' | 'logout' | 'upload' | 'download' | 'delete' | 'rename' | 'mkdir' | 'rmdir' | 'setstat' | 'denied'
export interface SftpAuditView { ts: string; kind: SftpAuditKind; user: string; ip: string; serverId?: string; path?: string; bytes?: number; detail?: string }

export interface TailscaleInfo {
  installed: boolean
  /** Verbunden (Status „Running“). */
  running: boolean
  ips: string[]
  /** Name im Tailnet, z. B. „mein-pc.tail1234.ts.net“. */
  dnsName?: string
  error?: string
}

export type SftpAccess = 'local' | 'tailscale' | 'playit'
export interface SftpAddress { kind: SftpAccess; label: string; host: string; port: number; note?: string }

export interface SftpStatus {
  enabled: boolean
  running: boolean
  port: number
  access: SftpAccess
  error?: string
  /** SHA256-Fingerprint des Host-Keys (so zeigen ihn WinSCP, FileZilla und OpenSSH beim ersten Verbinden). */
  fingerprint?: string
  connections: SftpConnectionView[]
  users: SftpUserView[]
  addresses: SftpAddress[]
  tailscale: TailscaleInfo
}

/** Meldung an die Oberfläche, wenn per SFTP eine Datei geändert wurde. */
export interface SftpChangeEvent {
  serverId: string
  serverName: string
  rel: string
  kind: 'write' | 'delete' | 'rename' | 'mkdir' | 'rmdir'
  user: string
  /** Der Server läuft gerade. */
  running: boolean
  /** Eine Mod oder ein Plugin (.jar in mods/ oder plugins/). */
  isMod: boolean
  /** Die Änderung wirkt erst nach einem Neustart (Mod/Plugin oder Konfiguration, während der Server läuft). */
  needsRestart: boolean
}
