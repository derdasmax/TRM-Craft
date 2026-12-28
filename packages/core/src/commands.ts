import type { DeepPartial, Settings } from './settings'
import type { ReleaseInfo, UpdaterState } from './updater'
import type { DeviceInfo, RemoteStatus, UploadRecord } from './remote'
import type { SetupCommands } from './setup'
import type { StorageReport, TrashEntry } from './storage'
import type { DiagCheck, Health } from './diagnose'
import type { ModVerdict, SecurityRulesInfo } from './security'
import type { BenchProgress, BenchResult } from './bench'
import type { DoctorState, PreflightWarning, Problem, ProblemDbInfo } from './problems'
import type { SftpAccess, SftpAuditView, SftpChangeEvent, SftpGrantView, SftpStatus, SftpUserView, TailscaleInfo } from './sftp'
import type { CloudflareStatus, DomainConfig, FirewallStatus, JoinInfo, NetInfo, ReachResult, TunnelState, UpnpStatus } from './net'
import type { BackupInfo, FileContent, FileEntry, PlayerAction, PlayerEntry, PlayerProfile, ScheduleTask, StatsSample, WorldInfo } from './ops'
import type { InstalledMod, ModInstallResult, ModpackInstallArgs, ModSearchArgs, ModSearchResult, ModSource, ModUpdate } from './mods'
import type { ConfigChange, ConfigDoc, ConfigFile, ConfigHit, ConfigProblem, DiscordState, FriendsChange, FriendsState, OffsiteSnapshot, OffsiteState, PhoneEvent, PhoneState, PregenPlan, PregenStart, PregenState, Statistics, TestDiff } from './features'
import type { ImportServerInput, SoftwareStatus, CreateServerInput, LogEvent, ProgressEvent, ServerRecord, ServerView, SystemMemory, SystemUsage, Loader, VersionInfo } from './servers'

/**
 * Einheitliche Command-API. UI (IPC) und später die Webseite (WebSocket)
 * rufen exakt dieselben Commands auf.
 */
export type Role = 'owner' | 'admin' | 'moderator' | 'viewer'

export interface AppInfo {
  name: string
  version: string
  platform: string
  dataDir: string
  isPackaged: boolean
  /** Anmeldename des Windows-Kontos (für die Begrüßung). */
  userName?: string
}

export interface CommandMap extends SetupCommands {
  'app.info': { args: void; result: AppInfo }
  'app.crash.get': { args: void; result: { when: string; version: string; platform: string; kind: string; text: string } | null }
  'app.crash.clear': { args: void; result: void }
  'app.clipboard': { args: { text: string }; result: void }
  'popup.resize': { args: { height: number }; result: void }
  'popup.close': { args: void; result: void }
  'tray.action': { args: { action: 'open-app' | 'open-flyout' | 'open-menu' | 'settings' | 'check-updates' | 'stop-all' | 'quit' | 'open-server'; id?: string }; result: void }
  'tray.state': { args: void; result: { tooltip: string; state: 'none' | 'ok' | 'warn'; popup: 'menu' | 'flyout' | null } }
  'app.relaunch': { args: void; result: void }
  'debug.report': { args: void; result: Record<string, unknown> }
  'app.log': { args: { level: 'info' | 'warn' | 'error'; msg: string }; result: void }
  'app.openLogs': { args: void; result: void }
  'settings.get': { args: void; result: Settings }
  'settings.update': { args: DeepPartial<Settings>; result: Settings }
  'window.uiReady': { args: void; result: void }
  /** Die erste Seite steht und lässt sich bedienen (Zeitmarke für `scripts/messen.mjs`). */
  'window.usable': { args: void; result: void }
  /** Das Fenster der Leistungsanzeige ist offen (true) oder zu: Nur dann misst die App Upload, Speicherplatz, Akku und Temperatur. */
  'window.usageDetails': { args: boolean; result: void }
  'window.minimize': { args: void; result: void }
  'window.toggleMaximize': { args: void; result: boolean }
  'window.close': { args: void; result: void }
  'window.isMaximized': { args: void; result: boolean }
  'shell.openExternal': { args: string; result: void }
  'updater.getState': { args: void; result: UpdaterState }
  'updater.check': { args: void; result: void }
  'updater.download': { args: void; result: void }
  'updater.installNow': { args: void; result: void }
  'updater.skipCountdown': { args: void; result: void }
  'updater.releases': { args: void; result: ReleaseInfo[] }
  'updater.rollback': { args: string; result: void }
  'system.memory': { args: void; result: SystemMemory }
  'versions.list': { args: Loader; result: VersionInfo[] }
  'java.list': { args: void; result: { major: number; path: string }[] }
  'java.repair': { args: void; result: number }
  'servers.list': { args: void; result: ServerView[] }
  'servers.create': { args: { token: string; input: CreateServerInput }; result: ServerRecord }
  'servers.update': { args: { id: string; patch: Partial<Pick<ServerRecord, 'name' | 'ramMb' | 'jvmPreset' | 'autoRestart' | 'autostart' | 'smartStart' | 'port' | 'backup' | 'notify' | 'limits'>> }; result: ServerRecord }
  'servers.start': { args: string; result: void }
  'servers.stop': { args: string; result: void }
  'servers.restart': { args: string; result: void }
  'servers.kill': { args: string; result: void }
  'servers.delete': { args: string; result: void }
  'servers.command': { args: { id: string; command: string }; result: void }
  'servers.logs': { args: string; result: string[] }
  'servers.properties.get': { args: string; result: Record<string, string> }
  'servers.properties.set': { args: { id: string; values: Record<string, string> }; result: void }
  'mods.search': { args: ModSearchArgs; result: ModSearchResult }
  'mods.installed': { args: string; result: InstalledMod[] }
  'mods.install': { args: { id: string; source: ModSource; projectId: string }; result: ModInstallResult }
  'mods.addFiles': { args: { id: string; paths: string[]; force?: boolean }; result: ModInstallResult }
  'mods.toggle': { args: { id: string; file: string; enabled: boolean }; result: void }
  'mods.remove': { args: { id: string; file: string }; result: void }
  'mods.checkUpdates': { args: string; result: ModUpdate[] }
  'mods.update': { args: { id: string; file: string }; result: void }
  'modpacks.install': { args: ModpackInstallArgs; result: { record: ServerRecord; warnings: string[] } }
  'servers.softwareStatus': { args: string; result: SoftwareStatus }
  'servers.updateSoftware': { args: string; result: void }
  'servers.clone': { args: { id: string; name: string }; result: ServerRecord }
  'servers.import': { args: ImportServerInput; result: ServerRecord }
  'servers.setIcon': { args: { id: string; png: string }; result: void }
  'servers.getIcon': { args: string; result: string | null }
  'players.list': { args: string; result: PlayerEntry[] }
  'players.profile': { args: { id: string; name: string }; result: PlayerProfile | null }
  'players.positions': { args: string; result: { name: string; x: number; y: number; z: number; dim: string }[] }
  'players.action': { args: { id: string; action: PlayerAction; name: string; arg?: string }; result: void }
  'files.list': { args: { id: string; path: string }; result: FileEntry[] }
  'files.read': { args: { id: string; path: string }; result: FileContent }
  'files.write': { args: { id: string; path: string; content: string }; result: void }
  'files.mkdir': { args: { id: string; path: string }; result: void }
  'files.delete': { args: { id: string; path: string }; result: void }
  'files.rename': { args: { id: string; from: string; to: string }; result: void }
  'files.unzip': { args: { id: string; path: string }; result: void }
  'files.upload': { args: { id: string; dir: string; paths: string[] }; result: number }
  'worlds.list': { args: string; result: WorldInfo[] }
  'worlds.setActive': { args: { id: string; name: string }; result: void }
  'worlds.export': { args: { id: string; name: string; dest: string }; result: void }
  'worlds.import': { args: { id: string; zipPath: string }; result: string }
  'worlds.reset': { args: { id: string; name: string }; result: void }
  'backups.list': { args: string; result: BackupInfo[] }
  'backups.create': { args: { id: string; label?: string }; result: BackupInfo }
  'backups.restore': { args: { id: string; file: string }; result: void }
  'backups.delete': { args: { id: string; file: string }; result: void }
  'schedules.list': { args: void; result: ScheduleTask[] }
  'schedules.save': { args: ScheduleTask; result: ScheduleTask }
  'schedules.delete': { args: string; result: void }
  'stats.history': { args: string; result: StatsSample[] }
  'spark.profiler': { args: { id: string; action: 'start' | 'stop' }; result: void }
  'notify.discordTest': { args: string; result: void }
  'dialog.open': { args: { filters?: { name: string; extensions: string[] }[] }; result: string | null }
  'dialog.save': { args: { defaultName: string }; result: string | null }
  'dialog.folder': { args: void; result: string | null }
  'net.info': { args: void; result: NetInfo }
  'net.join': { args: string; result: JoinInfo }
  'net.reach': { args: string; result: ReachResult[] }
  'net.upnp.status': { args: void; result: UpnpStatus }
  'net.upnp.open': { args: string; result: void }
  'net.upnp.close': { args: string; result: void }
  'net.firewall.status': { args: string; result: FirewallStatus }
  'net.firewall.add': { args: string; result: void }
  'net.firewall.remove': { args: string; result: void }
  'net.cf.verify': { args: void; result: CloudflareStatus }
  'net.domain.get': { args: string; result: DomainConfig | null }
  'net.domain.set': { args: { id: string; domain: string; sub: string; srv: boolean }; result: DomainConfig }
  'net.domain.remove': { args: string; result: void }
  'net.ddns.run': { args: void; result: void }
  'sftp.status': { args: void; result: SftpStatus }
  'sftp.setEnabled': { args: boolean; result: SftpStatus }
  'sftp.setPort': { args: number; result: SftpStatus }
  'sftp.setAccess': { args: SftpAccess; result: SftpStatus }
  'sftp.tailscale': { args: void; result: TailscaleInfo }
  'sftp.users.create': { args: { name: string; password?: string; publicKey?: string; grants: SftpGrantView[] }; result: SftpUserView }
  'sftp.users.update': { args: { name: string; password?: string; addPublicKey?: string; clearKeys?: boolean; grants?: SftpGrantView[]; enabled?: boolean }; result: SftpUserView }
  'sftp.users.remove': { args: string; result: void }
  'sftp.generatePassword': { args: void; result: string }
  'sftp.audit': { args: void; result: SftpAuditView[] }
  'sftp.disconnect': { args: string; result: void }
  'sftp.openInConnect': { args: { host: string; port: number; user: string }; result: boolean }
  'bench.run': { args: { network: boolean }; result: BenchResult }
  'bench.history': { args: void; result: BenchResult[] }
  'settings.export': { args: string; result: void }
  'settings.import': { args: string; result: Settings }
  'settings.reset': { args: string[]; result: Settings }
  'security.scan': { args: { serverId: string }; result: ModVerdict[] }
  'security.list': { args: { serverId: string }; result: ModVerdict[] }
  'security.release': { args: { serverId: string; file: string }; result: void }
  'security.rules': { args: void; result: SecurityRulesInfo }
  'security.rules.update': { args: void; result: { updated: boolean; info: SecurityRulesInfo } }
  'diagnose.run': { args: void; result: DiagCheck[] }
  'health.all': { args: void; result: Record<string, Health> }
  'storage.scan': { args: void; result: StorageReport }
  'storage.cleanup': { args: string[]; result: { removed: number; bytes: number; skipped: string[] } }
  'storage.trash': { args: void; result: TrashEntry[] }
  'storage.restore': { args: string; result: boolean }
  'storage.emptyTrash': { args: void; result: number }
  'problems.list': { args: { serverId: string }; result: Problem[] }
  'problems.counts': { args: void; result: Record<string, number> }
  'problems.fix': { args: { serverId: string; key: string }; result: { ok: boolean; message: string } }
  'problems.ignore': { args: { serverId: string; key: string }; result: void }
  'problems.resolve': { args: { serverId: string; key: string }; result: void }
  'problems.report': { args: { serverId: string; key?: string }; result: string }
  'problems.explainAi': { args: { serverId: string; key: string }; result: string }
  'problems.preflight': { args: { serverId: string }; result: PreflightWarning[] }
  'problems.doctor': { args: { serverId: string; action: 'start' | 'cancel' | 'undo' }; result: DoctorState }
  'problems.db.info': { args: void; result: ProblemDbInfo }
  'problems.db.update': { args: void; result: { updated: boolean; info: ProblemDbInfo } }
  'net.tunnel.state': { args: void; result: TunnelState }
  'net.tunnel.start': { args: void; result: void }
  'net.tunnel.stop': { args: void; result: void }
  'net.tunnel.retry': { args: void; result: void }
  'net.tunnel.server': { args: { id: string; java: boolean; bedrock: boolean }; result: void }
  'remote.status': { args: void; result: RemoteStatus }
  'remote.pairStart': { args: { upload: boolean }; result: RemoteStatus }
  'remote.pairCancel': { args: void; result: void }
  'remote.claim': { args: { siteUrl: string; code: string; upload: boolean }; result: void }
  'remote.devices': { args: void; result: DeviceInfo[] }
  'remote.revoke': { args: string; result: void }
  'remote.tunnel.setup': { args: { domain: string; sub: string }; result: RemoteStatus }
  'remote.tunnel.start': { args: void; result: void }
  'remote.tunnel.stop': { args: void; result: void }
  'remote.tunnel.service': { args: { install: boolean }; result: void }
  'remote.tunnel.remove': { args: void; result: void }
  'remote.uploads': { args: void; result: UploadRecord[] }
  'remote.undo': { args: string; result: void }
  'discord.state': { args: void; result: DiscordState }
  'discord.reconnect': { args: void; result: DiscordState }
  'discord.test': { args: string; result: void }
  'phone.state': { args: void; result: PhoneState }
  'phone.newTopic': { args: void; result: PhoneState }
  'phone.test': { args: PhoneEvent; result: void }
  'statistics.get': { args: { serverId?: string; days: number }; result: Statistics }
  'pregen.get': { args: string; result: PregenState }
  'pregen.start': { args: PregenStart; result: PregenState }
  'pregen.pause': { args: string; result: PregenState }
  'pregen.resume': { args: string; result: PregenState }
  'pregen.cancel': { args: string; result: PregenState }
  'configs.list': { args: string; result: { more: boolean; folder: string | null; files: ConfigFile[] } }
  'configs.read': { args: { id: string; path: string }; result: ConfigDoc }
  'configs.check': { args: { id: string; path: string; text: string }; result: { ok: boolean; problem?: ConfigProblem; moved: string[] } }
  'configs.save': { args: { id: string; path: string; hash?: string; text?: string; changes?: ConfigChange[] }; result: ConfigDoc }
  'configs.undo': { args: { id: string; path: string; version?: string }; result: ConfigDoc }
  'configs.search': { args: { id: string; query: string }; result: ConfigHit[] }
  'test.create': { args: { id: string; token: string }; result: ServerRecord }
  'test.changes': { args: string; result: TestDiff }
  'test.apply': { args: { id: string; paths?: string[] }; result: { applied: number; backup: string; restarted: boolean } }
  'test.delete': { args: string; result: void }
  'offsite.state': { args: void; result: OffsiteState }
  'offsite.connect': { args: { key?: string; fresh?: boolean }; result: Partial<OffsiteState> & { newKey?: string; needKey?: boolean } }
  'offsite.key': { args: void; result: string | null }
  'offsite.list': { args: void; result: OffsiteSnapshot[] }
  'offsite.run': { args: { serverId?: string }; result: void }
  'offsite.cancel': { args: void; result: void }
  'offsite.check': { args: { full: boolean }; result: void }
  'offsite.restore': { args: { snapshot: string; mode: 'new' | 'replace' }; result: void }
  'offsite.delete': { args: { snapshot: string }; result: void }
  'friends.get': { args: string; result: FriendsState }
  'friends.build': { args: string; result: FriendsState }
  'friends.share': { args: { id: string; on: boolean }; result: FriendsState }
  'friends.newLink': { args: string; result: FriendsState }
  'friends.choose': { args: { id: string; file: string; include: boolean }; result: FriendsState }
  'friends.export': { args: { id: string; dest: string }; result: FriendsState }
  'secrets.set': { args: { name: SecretName; value: string }; result: void }
  'secrets.has': { args: SecretName; result: boolean }
  'secrets.delete': { args: SecretName; result: void }
}

/** Namen der Geheimnisse, die verschlüsselt im Windows-Credential-Schutz (DPAPI) liegen. */
export type SecretName = 'curseforge' | 'cloudflare' | 'anthropic' | 'discord-bot' | 'offsite-access' | `discord:${string}`

/** Das Geräte-Token der Webseite wird nie über die UI gesetzt oder gelesen. */
export type InternalSecret = 'remote'

export type CommandName = keyof CommandMap
export type CommandArgs<K extends CommandName> = CommandMap[K]['args']
export type CommandResult<K extends CommandName> = CommandMap[K]['result']

/** Mindestrolle pro Command (für die Remote-API). Lokale UI ist immer Owner. */
export const commandRoles: Record<CommandName, Role> = {
  'app.info': 'viewer',
  'app.clipboard': 'owner',
  'popup.resize': 'owner',
  'popup.close': 'owner',
  'tray.action': 'owner',
  'tray.state': 'owner',
  'app.crash.get': 'viewer',
  'app.crash.clear': 'viewer',
  'app.relaunch': 'owner',
  'debug.report': 'owner',
  'app.log': 'owner',
  'app.openLogs': 'owner',
  'settings.get': 'viewer',
  'settings.update': 'admin',
  'window.uiReady': 'owner',
  'window.usable': 'owner',
  'window.usageDetails': 'owner',
  'window.minimize': 'owner',
  'window.toggleMaximize': 'owner',
  'window.close': 'owner',
  'window.isMaximized': 'owner',
  'shell.openExternal': 'owner',
  'setup.state': 'owner',
  'setup.choose': 'owner',
  'setup.partitions': 'owner',
  'setup.mount': 'owner',
  'setup.fastStartupOff': 'owner',
  'setup.share': 'owner',
  'setup.unshare': 'owner',
  'setup.legacy': 'owner',
  'setup.import': 'owner',
  'setup.migrationSeen': 'owner',
  'setup.autostart': 'owner',
  'setup.removeOldInstall': 'owner',
  'updater.getState': 'viewer',
  'updater.check': 'admin',
  'updater.download': 'admin',
  'updater.installNow': 'owner',
  'updater.skipCountdown': 'owner',
  'updater.releases': 'viewer',
  'updater.rollback': 'owner',
  'system.memory': 'viewer',
  'versions.list': 'viewer',
  'java.list': 'admin',
  'java.repair': 'admin',
  'servers.list': 'viewer',
  'servers.create': 'admin',
  'servers.update': 'admin',
  'servers.start': 'moderator',
  'servers.stop': 'moderator',
  'servers.restart': 'moderator',
  'servers.kill': 'admin',
  'servers.delete': 'admin',
  'servers.command': 'moderator',
  'servers.logs': 'viewer',
  'servers.properties.get': 'admin',
  'servers.properties.set': 'admin',
  'mods.search': 'viewer',
  'mods.installed': 'viewer',
  'mods.install': 'admin',
  'mods.addFiles': 'admin',
  'mods.toggle': 'admin',
  'mods.remove': 'admin',
  'mods.checkUpdates': 'viewer',
  'mods.update': 'admin',
  'modpacks.install': 'admin',
  'servers.softwareStatus': 'viewer',
  'servers.updateSoftware': 'admin',
  'servers.clone': 'admin',
  'servers.import': 'admin',
  'servers.setIcon': 'admin',
  'servers.getIcon': 'viewer',
  'players.list': 'viewer',
  'players.positions': 'viewer',
  'players.profile': 'viewer',
  'players.action': 'moderator',
  'files.list': 'admin',
  'files.read': 'admin',
  'files.write': 'admin',
  'files.mkdir': 'admin',
  'files.delete': 'admin',
  'files.rename': 'admin',
  'files.unzip': 'admin',
  'files.upload': 'admin',
  'worlds.list': 'viewer',
  'worlds.setActive': 'admin',
  'worlds.export': 'admin',
  'worlds.import': 'admin',
  'worlds.reset': 'admin',
  'backups.list': 'viewer',
  'backups.create': 'moderator',
  'backups.restore': 'admin',
  'backups.delete': 'admin',
  'schedules.list': 'viewer',
  'schedules.save': 'admin',
  'schedules.delete': 'admin',
  'stats.history': 'viewer',
  'spark.profiler': 'admin',
  'notify.discordTest': 'admin',
  'dialog.open': 'owner',
  'dialog.save': 'owner',
  'dialog.folder': 'owner',
  'net.info': 'viewer',
  'net.join': 'viewer',
  'net.reach': 'admin',
  'net.upnp.status': 'admin',
  'net.upnp.open': 'admin',
  'net.upnp.close': 'admin',
  'net.firewall.status': 'admin',
  'net.firewall.add': 'owner',
  'net.firewall.remove': 'owner',
  'net.cf.verify': 'admin',
  'net.domain.get': 'admin',
  'net.domain.set': 'admin',
  'net.domain.remove': 'admin',
  'net.ddns.run': 'admin',
  'sftp.status': 'admin',
  'sftp.setEnabled': 'admin',
  'sftp.setPort': 'admin',
  'sftp.setAccess': 'admin',
  'sftp.tailscale': 'admin',
  'sftp.users.create': 'admin',
  'sftp.users.update': 'admin',
  'sftp.users.remove': 'admin',
  'sftp.generatePassword': 'admin',
  'sftp.audit': 'admin',
  'sftp.disconnect': 'admin',
  'sftp.openInConnect': 'owner',
  'bench.run': 'admin',
  'bench.history': 'admin',
  'settings.export': 'owner',
  'settings.import': 'owner',
  'settings.reset': 'owner',
  'security.scan': 'admin',
  'security.list': 'viewer',
  'security.release': 'admin',
  'security.rules': 'viewer',
  'security.rules.update': 'admin',
  'diagnose.run': 'admin',
  'health.all': 'viewer',
  'storage.scan': 'admin',
  'storage.cleanup': 'admin',
  'storage.trash': 'admin',
  'storage.restore': 'admin',
  'storage.emptyTrash': 'admin',
  'problems.list': 'admin',
  'problems.counts': 'admin',
  'problems.fix': 'admin',
  'problems.ignore': 'admin',
  'problems.resolve': 'admin',
  'problems.report': 'admin',
  'problems.explainAi': 'admin',
  'problems.preflight': 'admin',
  'problems.doctor': 'admin',
  'problems.db.info': 'admin',
  'problems.db.update': 'admin',
  'net.tunnel.state': 'admin',
  'net.tunnel.start': 'owner',
  'net.tunnel.stop': 'owner',
  'net.tunnel.retry': 'owner',
  'net.tunnel.server': 'owner',
  'remote.status': 'owner',
  'remote.pairStart': 'owner',
  'remote.pairCancel': 'owner',
  'remote.claim': 'owner',
  'remote.devices': 'owner',
  'remote.revoke': 'owner',
  'remote.tunnel.setup': 'owner',
  'remote.tunnel.start': 'owner',
  'remote.tunnel.stop': 'owner',
  'remote.tunnel.service': 'owner',
  'remote.tunnel.remove': 'owner',
  'remote.uploads': 'owner',
  'remote.undo': 'owner',
  'discord.state': 'admin',
  'discord.reconnect': 'admin',
  'discord.test': 'admin',
  'phone.state': 'admin',
  'phone.newTopic': 'admin',
  'phone.test': 'admin',
  'statistics.get': 'viewer',
  'pregen.get': 'viewer',
  'pregen.start': 'admin',
  'pregen.pause': 'admin',
  'pregen.resume': 'admin',
  'pregen.cancel': 'admin',
  'configs.list': 'admin',
  'configs.read': 'admin',
  'configs.check': 'admin',
  'configs.save': 'admin',
  'configs.undo': 'admin',
  'configs.search': 'admin',
  'test.create': 'admin',
  'test.changes': 'admin',
  'test.apply': 'admin',
  'test.delete': 'admin',
  'offsite.state': 'admin',
  'offsite.connect': 'owner',
  'offsite.key': 'owner',
  'offsite.list': 'admin',
  'offsite.run': 'admin',
  'offsite.cancel': 'admin',
  'offsite.check': 'admin',
  'offsite.restore': 'admin',
  'offsite.delete': 'admin',
  'friends.get': 'viewer',
  'friends.build': 'admin',
  'friends.share': 'admin',
  'friends.newLink': 'admin',
  'friends.choose': 'admin',
  'friends.export': 'owner',
  'secrets.set': 'owner',
  'secrets.has': 'owner',
  'secrets.delete': 'owner',
}

const roleRank: Record<Role, number> = { viewer: 0, moderator: 1, admin: 2, owner: 3 }

export function roleAllows(role: Role, command: CommandName): boolean {
  return roleRank[role] >= roleRank[commandRoles[command]]
}

export const IPC_CHANNEL = 'trm:invoke'
export const IPC_EVENT_CHANNEL = 'trm:event'

export interface AppEvents {
  'app.navigate': { page: 'settings' | 'server' | 'dashboard' | 'network' | 'mods' | 'updates' | 'problems' | 'diagnose' | 'storage' | 'security' | 'statistics'; id?: string }
  /** Ob gerade ein Fenster zu sehen ist. Versteckt fragt die Oberfläche nichts ab und bekommt keine Live-Werte. */
  'window.visible': boolean
  'popup.shown': { view: 'menu' | 'flyout' }
  'window.maximized': boolean
  'settings.changed': Settings
  'updater.state': UpdaterState
  'servers.status': ServerView
  'servers.removed': string
  'servers.log': LogEvent
  'servers.progress': ProgressEvent
  'servers.stats': { id: string; sample: StatsSample }
  'net.tunnel': TunnelState
  'sftp.status': SftpStatus
  'bench.progress': BenchProgress
  'problems.changed': { scope: string }
  'problems.new': Problem
  'problems.doctor': DoctorState
  'sftp.change': SftpChangeEvent
  'remote.status': RemoteStatus
  'remote.upload': UploadRecord
  'system.usage': SystemUsage
  'discord.state': DiscordState
  'servers.pregen': { id: string; plan: PregenPlan | null }
  'servers.pack': { id: string; name: string; version: number; change: FriendsChange }
  'offsite.state': OffsiteState
  'offsite.done': { ok: boolean; result?: { serverId?: string; checked?: boolean; servers?: number }; error?: string }
}
export type EventName = keyof AppEvents
