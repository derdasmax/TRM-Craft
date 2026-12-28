import type { Loader } from './servers'

/** Discord-Bot. */
export interface NamedId { id: string; name: string }
export interface DiscordState {
  phase: 'off' | 'connecting' | 'online' | 'error'
  error?: string | null
  /** Ein Token ist hinterlegt. */
  configured: boolean
  bot: NamedId | null
  /** Link, mit dem man den Bot auf seinen Discord-Server einlädt. */
  invite: string | null
  /** Der Discord-Server, auf dem der Bot antwortet. */
  guild: string | null
  guilds: (NamedId & { roles: NamedId[]; channels: NamedId[] })[]
}

/** Benachrichtigungen aufs Handy. `people`: wen der Bot per Direktnachricht erreichen kann. */
export interface PhoneState { topic: string | null; url: string | null; bot: boolean; people: NamedId[] }
export type PhoneEvent = 'crash' | 'join' | 'problem' | 'update' | 'backup'

/** Statistik. Zeiten in Millisekunden. */
export interface StatTotals { runMs: number; sleepMs: number; crashes: number; peak: number; playMs: number; players: number }
export interface StatDay extends StatTotals { date: string }
export interface Statistics {
  from: string
  to: string
  /** Seit wann gezählt wird (`YYYY-MM-DD`). */
  since: string | null
  days: StatDay[]
  /** Montag bis Sonntag × 24 Stunden: wie viele Spieler im Schnitt online waren. */
  heat: number[][]
  totals: StatTotals
  previous: StatTotals
  servers: (StatTotals & { id: string; name: string })[]
  players: { name: string; playMs: number; days: number }[]
}

/** Welt vorgenerieren. */
export type Dimension = 'overworld' | 'nether' | 'end'
export interface PregenPlan {
  dimension: Dimension
  radius: number
  center: [number, number] | null
  mode: 'now' | 'night' | 'empty'
  from: string
  to: string
  wake: boolean
  state: 'waiting' | 'running' | 'paused' | 'done'
  percent: number
  chunks: number
  /** Chunks je Sekunde. */
  rate: number
  eta: string | null
  note: string | null
  created: number
  finished: number | null
  restart: boolean
}
export interface PregenState { supported: boolean; installed: boolean; freeBytes: number | null; chunkBytes: number; maxRadius: number; plan: PregenPlan | null }
export interface PregenStart { id: string; radius: number; dimension: Dimension; center?: [number, number]; mode: PregenPlan['mode']; from?: string; to?: string; wake?: boolean }

/** Einstellungsdateien als Formular. */
export type ConfigValue = string | number | boolean | (string | number | boolean)[]
export interface ConfigFile { path: string; group: string; size: number; modified: number; format: string }
export interface ConfigEntry {
  path: string[]
  kind: 'bool' | 'number' | 'text' | 'list'
  value: ConfigValue
  line: number
  comment?: string
  /** Nur in der Textansicht änderbar. */
  fixed: boolean
}
export interface ConfigProblem { line: number; message: string; hint?: string }
export interface ConfigDoc {
  path: string
  format: 'yaml' | 'toml' | 'json' | 'properties' | 'text'
  text: string
  hash: string
  entries: ConfigEntry[]
  /** Es gibt mehr Werte, als das Formular zeigt. */
  more: boolean
  history: { id: string; at: number; size: number }[]
  running: boolean
  problem?: ConfigProblem
}
export interface ConfigChange { path: string[]; value: ConfigValue }
export interface ConfigHit { path: string; group: string; key: string[]; value: ConfigValue; line: number }

/** Test-Server: Unterschiede zum echten Server. */
export interface TestChange {
  path: string
  area: 'mods' | 'plugins' | 'settings' | 'properties'
  kind: 'added' | 'changed' | 'removed'
  group: string
  from?: string
  to?: string
  /** Auch im echten Server geändert, seit es die Kopie gibt. */
  conflict: boolean
  chosen: boolean
}
export interface TestDiff { original: { id: string; name: string; running: boolean }; otherVersion: boolean; changes: TestChange[] }

/** Verschlüsselte Backups an einem zweiten Ort. */
export interface OffsiteState {
  ready: boolean
  job: { label: string; percent: number | null } | null
  lastTry: number
  lastOk: number
  error: string | null
  checked: number
  checkError: string | null
  sent: number
}
export interface OffsiteSnapshot { id: string; serverId: string; name: string; loader: Loader; mcVersion: string; host: string; at: number; size: number; files: number }

/** Modpack für Freunde. */
export interface FriendsMod { title: string; file: string; version?: string; sha1: string; size: number; from: 'modrinth' | 'file'; included: boolean; why: 'client' | 'server' | 'manual' }
export interface FriendsChange { version: number; at: number; added: string[]; removed: string[]; updated: string[] }
export interface FriendsPack {
  version: number
  built: number
  file: string
  size: number
  shared: boolean
  loader: Loader
  loaderVersion: string
  address: string | null
  mods: FriendsMod[]
  changes: FriendsChange[]
  error: string | null
}
export interface FriendsState {
  supported: boolean
  loader: Loader
  pack: FriendsPack | null
  /** Mods wurden geändert, die neue Version entsteht gleich von selbst. */
  outdated?: boolean
  links: { kind: 'tunnel' | 'lan'; url: string }[]
  prism?: string | null
  /** Port der Freigabe im Heimnetz, wenn sie läuft. */
  share: number | null
  shareError: string | null
}
