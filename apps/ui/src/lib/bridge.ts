import type { AppEvents, CommandArgs, CommandName, CommandResult, EventName, Settings } from '@trm/core'
import { defaultSettings, mergeSettings } from '@trm/core'

interface TrmBridge {
  invoke(command: string, args?: unknown): Promise<unknown>
  on(event: string, cb: (payload: unknown) => void): () => void
  pathForFile?(file: File): string
}
interface TauriGlobal {
  core: { invoke(cmd: string, args?: unknown): Promise<unknown> }
  event: { listen(event: string, cb: (e: { payload: { name: string; payload: unknown } }) => void): Promise<() => void> }
}
declare global {
  interface Window { trm?: TrmBridge; __TAURI__?: TauriGlobal }
}

/** Rust-Version (Tauri): ein einziger Befehl `trm_invoke`, Ereignisse kommen gesammelt als `trm:event`. */
function tauriBridge(t: TauriGlobal): TrmBridge {
  const asError = (e: unknown): Error => new Error(typeof e === 'string' ? e : ((e as { error?: string })?.error ?? 'Unbekannter Fehler'))
  return {
    invoke: (command, args) => t.core.invoke('trm_invoke', { command, args: args ?? null }).catch((e) => { throw asError(e) }),
    on(event, cb) {
      let off: (() => void) | undefined
      let gone = false
      void t.event.listen('trm:event', (e) => { if (e.payload?.name === event) cb(e.payload.payload) }).then((u) => { if (gone) u(); else off = u })
      return () => { gone = true; off?.() }
    },
  }
}

/** Browser-Fallback für `pnpm dev` ohne Electron (Einstellungen in localStorage). */
function browserBridge(): TrmBridge {
  const KEY = 'trm-settings'
  let settings: Settings = defaultSettings
  try { settings = mergeSettings(defaultSettings, JSON.parse(localStorage.getItem(KEY) ?? '{}')) } catch { /* ignore */ }
  const listeners = new Set<(e: string, p: unknown) => void>()
  return {
    async invoke(command, args) {
      switch (command) {
        case 'app.info': return { name: 'TRM-Craft', version: '0.0.0-dev', platform: 'web', dataDir: '(Browser)', isPackaged: false }
        case 'settings.get': return settings
        case 'settings.update':
          settings = mergeSettings(settings, args as never)
          try { localStorage.setItem(KEY, JSON.stringify(settings)) } catch { /* ignore */ }
          listeners.forEach((l) => l('settings.changed', settings))
          return settings
        case 'system.memory': return { totalMb: 16384, freeMb: 8000 }
        case 'servers.list': return []
        case 'versions.list': return [{ id: '1.21.4', type: 'release' }, { id: '1.21.3', type: 'release' }, { id: '1.20.6', type: 'release' }]
        case 'secrets.has': return false
        case 'mods.installed': return []
        case 'mods.search': return { hits: [], total: 0 }
        case 'stats.history': case 'players.list': case 'backups.list': case 'worlds.list': case 'schedules.list': return []
        case 'servers.getIcon': return null
        case 'net.info': return { publicIp: null, localIps: [] }
        case 'net.join': return {}
        case 'net.domain.get': return null
        case 'net.tunnel.state': return { status: 'stopped', lines: [] }
        case 'sftp.status': return { enabled: false, running: false, port: 2022, access: 'local', connections: [], users: [], addresses: [], tailscale: { installed: false, running: false, ips: [] } }
        case 'sftp.audit': return []
        case 'remote.status': return { enabled: false, listening: false, mode: 'tunnel', port: 47821, tunnel: { phase: 'none', serviceInstalled: false, lines: [] }, devices: 0, sessions: [] }
        case 'updater.releases': return [{ version: '0.1.6', date: new Date().toISOString(), notes: '### Neu\n- Update-Center', prerelease: false, current: true }, { version: '0.1.5', date: new Date(Date.now() - 864e5 * 2).toISOString(), notes: '### Fehlerbehebungen\n- Java-Download', prerelease: false, current: false }]
        case 'java.list': return [{ major: 21, path: 'C:\\Users\\Max\\AppData\\Local\\TRM-Craft\\runtimes\\java-21\\bin\\java.exe' }]
        case 'servers.softwareStatus': return { supported: true, current: '1.21.4-232', latest: '1.21.4-240', available: true }
        case 'mods.checkUpdates': return [{ file: 'worldedit.jar', title: 'WorldEdit', from: '7.3.4', to: '7.3.8' }]
        case 'remote.uploads': return []
        case 'remote.devices': return []
        case 'remote.pairStart': return { enabled: false, listening: false, mode: 'tunnel', port: 47821, tunnel: { phase: 'none', serviceInstalled: false, lines: [] }, devices: 0, sessions: [] }
        case 'updater.getState': return { phase: 'uptodate', currentVersion: '0.0.0-dev' }
        case 'window.toggleMaximize': case 'window.isMaximized': return false
        default: return undefined
      }
    },
    on(event, cb) {
      const l = (e: string, p: unknown) => e === event && cb(p)
      listeners.add(l)
      return () => listeners.delete(l)
    },
  }
}

/**
 * Im Programm (Electron) gibt es immer `window.trm`. Fehlt es dort, ist der Preload-Teil nicht geladen worden. Dann nicht
 * stillschweigend die Browser-Attrappe nehmen (sie täuscht „keine Server“ vor), sondern laut scheitern.
 */
const inElectron = typeof navigator !== 'undefined' && /Electron\//.test(navigator.userAgent)
export const bridgeMissing = inElectron && !window.trm
const bridge: TrmBridge = window.trm ?? (window.__TAURI__ ? tauriBridge(window.__TAURI__) : bridgeMissing ? { invoke: () => Promise.reject(new Error('Die Verbindung zum Programm fehlt (Preload nicht geladen).')), on: () => () => {} } : browserBridge())
export const isElectron = !!window.trm || !!window.__TAURI__
export const pathForFile = (f: File): string | null => bridge.pathForFile?.(f) || null

/**
 * Lesende Befehle bekommen ein Zeitlimit. Antwortet der Hauptprozess nicht, endet der Aufruf mit einem Fehler,
 * statt dass eine Seite ewig im Ladezustand bleibt. Aktionen (Installieren, Sichern, Dialoge …) laufen ohne Limit.
 */
const TIMEOUT_MS: Record<string, number> = {
  'app.info': 10_000, 'settings.get': 10_000, 'updater.getState': 10_000, 'servers.list': 10_000, 'system.memory': 10_000,
  'servers.logs': 10_000, 'servers.properties.get': 10_000, 'servers.getIcon': 10_000, 'mods.installed': 10_000, 'players.list': 10_000,
  'files.list': 10_000, 'worlds.list': 10_000, 'backups.list': 10_000, 'schedules.list': 10_000, 'stats.history': 10_000,
  'net.join': 10_000, 'sftp.status': 15_000, 'sftp.audit': 10_000, 'sftp.tailscale': 15_000, 'net.firewall.status': 15_000, 'net.domain.get': 10_000, 'net.tunnel.state': 10_000, 'secrets.has': 10_000,
  'remote.status': 10_000, 'remote.devices': 10_000, 'remote.uploads': 10_000, 'java.list': 10_000,
  // Diese brauchen das Netzwerk und dürfen länger dauern.
  'net.info': 20_000, 'net.upnp.status': 20_000, 'versions.list': 25_000, 'updater.releases': 25_000, 'servers.softwareStatus': 25_000,
}
/** Electron hängt „Error invoking remote method …: Error:“ vor jede Fehlermeldung. Für die Oberfläche bleibt nur der eigentliche Text. */
const cleanError = (e: unknown): unknown => (e instanceof Error ? Object.assign(e, { message: e.message.replace(/^Error invoking remote method '[^']+': (?:\w*Error: )?/, '') }) : e)

export function invoke<K extends CommandName>(command: K, ...args: CommandArgs<K> extends void ? [] : [CommandArgs<K>]): Promise<CommandResult<K>> {
  const p = (bridge.invoke(command, args[0]) as Promise<CommandResult<K>>).catch((e) => { throw cleanError(e) })
  const ms = TIMEOUT_MS[command]
  if (!ms) return p
  return new Promise<CommandResult<K>>((resolve, reject) => {
    const timer = setTimeout(() => {
      console.error(`IPC-Zeitüberschreitung: ${command} nach ${ms} ms`)
      reject(new Error(`Zeitüberschreitung nach ${Math.round(ms / 1000)} Sekunden („${command}“). Die App antwortet nicht.`))
    }, ms)
    p.then((v) => { clearTimeout(timer); resolve(v) }, (e) => { clearTimeout(timer); reject(e) })
  })
}
export function onEvent<K extends EventName>(event: K, cb: (payload: AppEvents[K]) => void): () => void {
  return bridge.on(event, cb as (p: unknown) => void)
}
