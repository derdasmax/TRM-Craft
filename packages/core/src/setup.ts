/** Erster Start, Dual-Boot und Datenübernahme. Nur am PC selbst, nie über die Remote-API. */
export type SetupOs = 'windows' | 'linux'
export type AutostartMode = 'off' | 'login' | 'service'

export interface SharedFolder {
  path: string
  /** Die Partition ist gerade eingebunden. */
  mounted: boolean
  /** Die App arbeitet in diesem Lauf mit dem gemeinsamen Ordner. */
  active: boolean
  visits: Partial<Record<SetupOs, { host: string; version: string; lastMs: number }>>
}

export interface SetupState {
  os: SetupOs
  distro: { kind: 'wild-os' | 'debian-based' | 'other-linux'; id: string; pretty_name: string; version_id: string | null } | null
  choice: SetupOs | null
  dual: boolean
  shared: SharedFolder | null
  dataDir: string
  configDir: string
  toolsDir: string
  fastStartup: 'on' | 'off' | 'unknown'
  fastStartupAdvice: string | null
  migration: { servers: number; backup: string; keys: number; lostKeys: string[] } | null
  autostart: AutostartMode
  /** Neben der App im Benutzerordner liegt noch eine Installation für alle Benutzer. */
  oldInstall: 'deb' | 'msi' | null
}

export interface SetupPartition {
  name: string
  fstype: string
  label: string | null
  uuid: string
  size_bytes: number
  mountpoint: string | null
  /** Dauerhaft eingebunden, also auch nach einem Neustart da. */
  ready: boolean
  /** Auf der Partition liegt Windows selbst. */
  system: boolean
  /** Das andere System hat hier schon einen gemeinsamen Ordner angelegt. */
  inUse: boolean
}

export interface MigrationReport {
  backup_dir: string | null
  servers_found: number
  servers_imported: string[]
  files_copied: number
  bytes_copied: number
  skipped: string[]
  warnings: string[]
}

export interface SetupCommands {
  'setup.state': { args: void; result: SetupState }
  'setup.choose': { args: { os: SetupOs; dual?: boolean }; result: { chosen: SetupOs; detected: SetupOs; mismatch: string | null } }
  'setup.partitions': { args: void; result: SetupPartition[] }
  'setup.mount': { args: { uuid: string }; result: { path: string } }
  'setup.fastStartupOff': { args: void; result: void }
  /** `path` ist das Laufwerk oder ein Ordner darauf; darin entsteht `TRM-Craft`. Danach startet die App neu. */
  'setup.share': { args: { path: string; copy: boolean }; result: MigrationReport }
  'setup.unshare': { args: { copy: boolean }; result: MigrationReport }
  'setup.legacy': { args: void; result: { path: string; servers: string[] }[] }
  'setup.import': { args: { path: string }; result: MigrationReport }
  'setup.migrationSeen': { args: void; result: void }
  'setup.removeOldInstall': { args: void; result: void }
  'setup.autostart': { args: { mode: AutostartMode }; result: AutostartMode }
}
