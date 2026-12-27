export interface NetInfo {
  publicIp: string | null
  localIps: string[]
}

export interface ReachResult {
  /** Server läuft und ist von außen erreichbar. */
  online: boolean
  /** Geprüfte Adresse (IP:Port). */
  address: string
  /** Kurze Erklärung, falls nicht erreichbar. */
  hint?: string
}

export interface UpnpStatus {
  available: boolean
  externalIp?: string
  /** Von TRM-Craft angelegte Weiterleitungen (Port/Protokoll). */
  mapped: { port: number; protocol: 'TCP' | 'UDP' }[]
}

export interface FirewallStatus {
  supported: boolean
  rules: { port: number; protocol: 'TCP' | 'UDP'; present: boolean }[]
  /** Hinweis, wenn TRM-Craft die Firewall nicht selbst ändern kann oder keine aktiv ist (nur Rust-Version). */
  note?: string
}

export interface CloudflareStatus {
  ok: boolean
  message?: string
}

export interface DomainConfig {
  serverId: string
  /** Vollständiger Hostname, z. B. play.meinname.net */
  host: string
  zoneName: string
  /** Java-SRV-Eintrag angelegt, damit Spieler ohne Port joinen können. */
  srv: boolean
  lastIp?: string
  lastUpdated?: number
}

export interface TunnelState {
  status: 'stopped' | 'downloading' | 'starting' | 'running' | 'error'
  /** Link, über den der Agent mit dem playit.gg-Konto verbunden wird. */
  claimUrl?: string
  /** Letzte Ausgabezeilen des Agenten. */
  lines: string[]
  error?: string
  /** Adressen deiner playit.gg-Tunnel, mit denen Mitspieler beitreten. */
  addresses?: { address: string; name?: string; proto: string }[]
  /** Tunnel, die TRM-Craft für dich anlegt (SFTP, Minecraft Java/Bedrock) und wie weit sie sind. */
  tunnels?: TunnelEntry[]
  /** Wie oft der Agent nach einem Absturz automatisch neu gestartet wurde. */
  restarts?: number
}

export interface TunnelEntry {
  /** `sftp`, `java:<serverId>` oder `bedrock:<serverId>`. */
  key: string
  name: string
  status: 'pending' | 'ok' | 'needs-premium' | 'error'
  /** Öffentliche Adresse, z. B. „xyz.gl.at.ply.gg:12345“. */
  address?: string
  message?: string
}

export interface JoinInfo {
  java?: { address: string; note?: string }
  bedrock?: { address: string; port: number }
}
