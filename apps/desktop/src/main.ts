import { app, BrowserWindow, clipboard, dialog, globalShortcut, ipcMain, Notification, powerMonitor, safeStorage, session, shell } from 'electron'
import { defaultSettings, IPC_CHANNEL, IPC_EVENT_CHANNEL, LOADER_INFO, onHealthy, onStart, type CommandName, type ServerView } from '@trm/core'
import { dataDir, settingsFile } from './paths'
import { SettingsStore } from './settings-store'
import { UpdaterService } from './updater'
import { loadGuard, saveGuard } from './guard-store'
import { rollbackTo } from './rollback'
import { TrayController } from './tray'
import { Popups } from './popups'
import { registerShutdownHook, stopAll } from './lifecycle'
import { activeWorld, buildJoinInfo, diffServerEvents, checkReachable, Cloudflare, Ddns, Firewall, installModpack, isDiscordWebhook, localIps, ModManager, PlayitTunnel, allowHost, SecurityService, computeHealth, applyCleanup, emptyTrash, restoreFromTrash, scanStorage, trashList, type CleanupInput, findFreePort, isPortFree, isUdpPortFree, publicIp, type WantedTunnel, ruleName, Scheduler, ServerManager, UpnpClient } from '@trm/servers'
import { Notifier } from './notifier'
import type { ServerSummary, UploadServer } from '@trm/remote'
import { commandRoles } from '@trm/core'
import { homedir, userInfo } from 'node:os'
import { appendFileSync, mkdirSync, readFileSync, unlinkSync, writeFileSync } from 'node:fs'
import { RemoteHost } from './remote-host'
import { fetchReleases } from './releases'
import { startUsageSampler } from './usage'
import { join } from 'node:path'
import { clearCrash, crashFile, loadCrash, redact, saveCrash } from './crashreport'
import { SecretStore } from './secrets'
import { SftpHost } from './sftp-host'
import { AssistantHost } from './assistant-host'
import { runDiagnose } from './diagnose'
import { SecurityHost } from './security-host'
import { loadHistory, runBenchmark, saveResult } from './benchmark'
import { logDir, writeLog } from './logger'

/** Öffnet Links/Ordner im Standardprogramm. In automatischen Tests (nur ungepackt, TRM_NO_EXTERNAL=1) wird nichts gestartet. */
const NO_EXTERNAL = !app.isPackaged && process.env.TRM_NO_EXTERNAL === '1'
const extOpenExternal = (url: string) => (NO_EXTERNAL ? Promise.resolve() : shell.openExternal(url))
const extOpenPath = (p: string) => (NO_EXTERNAL ? Promise.resolve('') : shell.openPath(p))

const DEV_URL = process.env.TRM_DEV_URL
let win: BrowserWindow | null = null
let onUiReady: () => void = () => {}
let splash: BrowserWindow | null = null
let settings: SettingsStore
let updater: UpdaterService
let servers: ServerManager
let mods: ModManager
let scheduler: Scheduler
let notifier: Notifier
let ddns: Ddns
let remote: RemoteHost
let stopUsage: (() => void) | null = null
const eventPrev = new Map<string, { status: ServerView['status']; players: string[] }>()
let tunnel: PlayitTunnel
let sftp: SftpHost
let assistant: AssistantHost
let benchRunning = false
let security: SecurityHost
let securityService: SecurityService
const upnp = new UpnpClient()
let upnpReady = false
const firewall = new Firewall()
/** Von TRM-Craft angelegte UPnP-Weiterleitungen je Server. */
const mapped = new Map<string, { port: number; protocol: 'TCP' | 'UDP' }[]>()

/** Kompakter Überblick für `hello` und `snapshot`. */
function summaries(): ServerSummary[] {
  return servers.list().map((s) => {
    const last = servers.statsHistory(s.id).at(-1)
    return { id: s.id, name: s.name, edition: s.edition, loader: s.loader, mcVersion: s.mcVersion, status: s.status, players: s.players, port: s.port, uptimeMs: s.startedAt ? Date.now() - s.startedAt : null, cpu: last?.cpu, ramMb: last?.ramMb, tps: last?.tps, crash: s.lastCrash ? { kind: s.lastCrash.kind, message: s.lastCrash.message } : undefined }
  })
}
const isCommand = (c: string): c is CommandName => c in commandRoles

/** Alle Ports, die Spieler für diesen Server erreichen müssen. */
function serverPorts(id: string): { port: number; protocol: 'TCP' | 'UDP' }[] {
  const r = servers.recordOf(id)
  const list: { port: number; protocol: 'TCP' | 'UDP' }[] = [{ port: r.port, protocol: r.edition === 'bedrock' ? 'UDP' : 'TCP' }]
  if (r.bedrockPort) list.push({ port: r.bedrockPort, protocol: 'UDP' })
  return list
}

/** Entfernt unsere Weiterleitungen beim Beenden (höchstens 3 s warten). */
function upnpCleanup(): Promise<unknown> {
  const all = [...mapped.values()].flat()
  if (!all.length) return Promise.resolve()
  return Promise.race([Promise.all(all.map((m) => upnp.deleteMapping(m.port, m.protocol).catch(() => {}))), new Promise((r) => setTimeout(r, 3000))])
}

async function ensureUpnp() {
  if (!upnpReady) upnpReady = await upnp.connect().catch(() => false)
  if (!upnpReady) throw new Error('Kein UPnP-Router gefunden. Aktiviere UPnP im Router oder leite die Ports manuell weiter.')
}
let secrets: SecretStore
let quitting = false
const HEALTHY_AFTER_MS = 20_000

// Grafikbeschleunigung muss vor `ready` abgeschaltet werden. Die Einstellung wird deshalb früh direkt aus der Datei gelesen.
try {
  const raw = JSON.parse(readFileSync(settingsFile(), 'utf8')) as { hardwareAcceleration?: boolean }
  if (raw.hardwareAcceleration === false) app.disableHardwareAcceleration()
} catch { /* keine Einstellungen vorhanden: Standard */ }

const gotLock = app.requestSingleInstanceLock()
if (!gotLock) app.quit()

/** Zähler je Ereignisart für den Flacker-Bericht (Einstellungen → Darstellung). */
const eventCounts = new Map<string, number>()
function emit(event: string, payload: unknown) {
  if (event === 'settings.changed') applyShortcut()
  eventCounts.set(event, (eventCounts.get(event) ?? 0) + 1)
  win?.webContents.send(IPC_EVENT_CHANNEL, event, payload)
  for (const w of popups?.all() ?? []) w.webContents.send(IPC_EVENT_CHANNEL, event, payload)
}

function isAllowedUrl(url: string): boolean {
  if (DEV_URL && url.startsWith(DEV_URL)) return true
  return url.startsWith('file://')
}

let popups: Popups | null = null
let trayCtl: TrayController | null = null

/** Zeigt das Hauptfenster (auch aus dem Tray) und holt es nach vorn. */
function showMain() {
  if (!win) return
  if (win.isMinimized()) win.restore()
  win.show(); win.focus()
}

function trayStatus() {
  const list = servers?.list() ?? []
  const running = list.filter((v) => v.status === 'running' || v.status === 'starting')
  const counts = assistant?.counts() ?? {}
  return { running: running.length, servers: list.length, players: list.reduce((n, v) => n + v.players.length, 0), problems: Object.values(counts).reduce((a, b) => a + b, 0) }
}

function trayAction(action: string, id?: string) {
  popups?.hideAll()
  switch (action) {
    case 'open-app': return showMain()
    case 'open-flyout': return popups?.show('flyout', trayCtl?.bounds())
    case 'open-menu': return popups?.show('menu', trayCtl?.bounds())
    case 'settings': showMain(); return emit('app.navigate', { page: 'settings' })
    case 'open-server': showMain(); return emit('app.navigate', { page: 'server', id })
    case 'check-updates': return void updater.check()
    case 'stop-all': return void stopAll()
    case 'quit': {
      const n = servers?.activeCount() ?? 0
      if (n === 0) return void app.quit()
      const r = dialog.showMessageBoxSync({ type: 'question', buttons: ['Server stoppen und beenden', 'Abbrechen'], defaultId: 0, cancelId: 1, title: 'TRM-Craft beenden', message: n === 1 ? 'Ein Server läuft noch.' : `${n} Server laufen noch.`, detail: 'Die Server werden sauber gestoppt (Welt wird gespeichert), danach wird TRM-Craft beendet.' })
      if (r === 0) app.quit()
      return
    }
  }
}

/** Globales Tastenkürzel für die Schnellansicht. Ungültige oder belegte Kürzel werden protokolliert und ignoriert. */
let registeredShortcut = ''
function applyShortcut() {
  const acc = settings.get().tray.shortcut
  if (acc === registeredShortcut) return
  if (registeredShortcut) { try { globalShortcut.unregister(registeredShortcut) } catch { /* ignorieren */ } registeredShortcut = '' }
  if (!acc) return
  try {
    if (globalShortcut.register(acc, () => popups?.toggle('flyout', trayCtl?.bounds()))) registeredShortcut = acc
    else writeLog('main', 'WARN', `Tastenkürzel ${acc} ist schon belegt.`)
  } catch (e) { writeLog('main', 'WARN', `Tastenkürzel ${acc} ungültig: ${e instanceof Error ? e.message : String(e)}`) }
}

const handlers: Record<CommandName, (args: any) => unknown> = {
  'app.info': () => ({
    name: app.getName(),
    version: app.getVersion(),
    platform: process.platform,
    dataDir: dataDir(),
    isPackaged: app.isPackaged,
    userName: userInfo().username,
  }),
  'app.crash.get': () => loadCrash(crashFile(dataDir())),
  'app.crash.clear': () => clearCrash(crashFile(dataDir())),
  'app.clipboard': ({ text }) => clipboard.writeText(String(text).slice(0, 200_000)),
  'popup.resize': () => undefined,
  'popup.close': () => popups?.hideAll(),
  'tray.action': ({ action, id }) => trayAction(action, id),
  'tray.state': () => ({ ...(trayCtl?.current() ?? { tooltip: '', state: 'none' as const }), popup: popups?.isVisible('menu') ? ('menu' as const) : popups?.isVisible('flyout') ? ('flyout' as const) : null }),
  'app.relaunch': () => { app.relaunch(); app.quit() },
  'window.uiReady': () => onUiReady(),
  'app.log': ({ level, msg }) => writeLog('renderer', level === 'error' ? 'ERROR' : level === 'warn' ? 'WARN' : 'INFO', String(msg).slice(0, 4000)),
  'app.openLogs': () => { void extOpenPath(logDir()) },
  'debug.report': () => ({
    version: app.getVersion(),
    electron: process.versions.electron,
    chrome: process.versions.chrome,
    platform: `${process.platform} ${process.arch} ${process.getSystemVersion?.() ?? ''}`.trim(),
    gpu: app.getGPUFeatureStatus(),
    hardwareAcceleration: settings.get().hardwareAcceleration,
    grafikAbstuerze: gpuCrashes.length,
    events: Object.fromEntries(eventCounts),
    processes: app.getAppMetrics().map((m) => ({ type: m.type, cpu: Math.round(m.cpu.percentCPUUsage * 10) / 10, memMb: Math.round(m.memory.workingSetSize / 1024) })),
    servers: servers.list().map((v) => ({ name: v.name, status: v.status, players: v.players.length })),
  }),
  'settings.get': () => settings.get(),
  'settings.update': (patch) => {
    const before = JSON.stringify(settings.get().remote)
    const beforeSftp = JSON.stringify(settings.get().sftp)
    const next = settings.update(patch)
    updater?.applySettings()
    if (remote && JSON.stringify(next.remote) !== before) void remote.apply()
    if (sftp && JSON.stringify(next.sftp) !== beforeSftp) void sftp.apply()
    syncPlayit()
    emit('settings.changed', next)
    return next
  },
  'window.minimize': () => win?.minimize(),
  'window.toggleMaximize': () => {
    if (!win) return false
    if (win.isMaximized()) win.unmaximize()
    else win.maximize()
    return win.isMaximized()
  },
  'window.close': () => win?.close(),
  'window.isMaximized': () => win?.isMaximized() ?? false,
  'updater.getState': () => updater.getState(),
  'updater.check': () => updater.check(),
  'updater.download': () => updater.download(),
  'updater.installNow': () => updater.installNow(),
  'updater.skipCountdown': () => updater.skipCountdown(),
  'system.memory': () => servers.memory(),
  'versions.list': (loader) => servers.versions(loader),
  'updater.releases': () => fetchReleases(app.getVersion()),
  'updater.rollback': async (version) => { if (!/^\d+\.\d+\.\d+(-[\w.]+)?$/.test(version)) throw new Error('Ungültige Version.'); await rollbackTo(version) },
  'java.list': () => servers.javaInstalled(),
  'java.repair': () => servers.javaRepair(),
  'servers.list': () => servers.list(),
  'servers.create': async ({ token, input }) => { const v = await servers.create(token, input); syncPlayit(); return v },
  'servers.update': async ({ id, patch }) => { const v = await servers.update(id, patch); syncPlayit(); return v },
  'servers.start': async (id) => { await security.guardStart(id).catch(() => {}); return servers.start(id) },
  'servers.stop': (id) => servers.stop(id),
  'servers.restart': (id) => servers.restart(id),
  'servers.kill': (id) => servers.kill(id),
  'servers.delete': async (id) => {
    await servers.remove(id)
    scheduler.removeForServer(id)
    await ddns.remove(id).catch(() => {})
    if (mapped.has(id)) await upnp.deleteMapping(mapped.get(id)![0]!.port, 'TCP').catch(() => {})
    notifier.forget(id)
    secrets.delete(`discord:${id}`)
    sftp.dropServer(id)
    emit('settings.changed', settings.update({ playit: { servers: Object.fromEntries(Object.entries(settings.get().playit.servers).filter(([k]) => k !== id)) } }))
    syncPlayit()
  },
  'servers.command': ({ id, command }) => servers.command(id, command),
  'bench.run': async ({ network }) => {
    if (servers.activeCount() > 0) throw new Error('Stoppe zuerst alle Server: Sie würden das Ergebnis verfälschen (und der Benchmark bremst sie aus).')
    if (benchRunning) throw new Error('Der Benchmark läuft schon.')
    benchRunning = true
    try { const r = await runBenchmark({ dir: join(dataDir(), 'bench-tmp'), network, ms: process.env.TRM_BENCH_FAST ? 250 : 3000, diskMb: process.env.TRM_BENCH_FAST ? 8 : 128, onProgress: (p) => emit('bench.progress', p) }); saveResult(join(dataDir(), 'benchmarks.json'), r); return r } finally { benchRunning = false }
  },
  'bench.history': () => loadHistory(join(dataDir(), 'benchmarks.json')),
  // Export ohne Geheimnisse: Einstellungen enthalten keine Schlüssel (die liegen im Schlüsselspeicher), Gerätenamen und Kopplungsdaten bleiben aber hier.
  'settings.export': (dest) => { const { remote, ...rest } = settings.get(); writeFileSync(dest, JSON.stringify({ trmcraft: 1, settings: { ...rest, remote: { ...remote, allowedOrigins: [], tlsCertPath: '', tlsKeyPath: '', publicHost: '', deviceName: '' } } }, null, 2)); },
  'settings.import': (src) => {
    const j = JSON.parse(readFileSync(src, 'utf8')) as { trmcraft?: number; settings?: unknown }
    if (j.trmcraft !== 1 || !j.settings) throw new Error('Das ist keine TRM-Craft-Einstellungsdatei.')
    const { remote: _remote, ...incoming } = (j.settings ?? {}) as Record<string, unknown>
    const next = settings.update(incoming as never); updater?.applySettings(); emit('settings.changed', next); void sftp?.apply(); syncPlayit(); return next
  },
  'settings.reset': (keys) => {
    const d = defaultSettings as unknown as Record<string, unknown>; const patch: Record<string, unknown> = {}
    for (const k of keys) if (k in d && !['onboardingDone', 'remote'].includes(k)) patch[k] = d[k]
    const next = settings.update(patch as never); updater?.applySettings(); emit('settings.changed', next); void sftp?.apply(); syncPlayit(); return next
  },
  'security.scan': ({ serverId }) => security.scan(serverId),
  'security.list': ({ serverId }) => security.list(serverId),
  'security.release': ({ serverId, file }) => security.release(serverId, file),
  'security.rules': () => securityService.rulesInfo(),
  'security.rules.update': () => securityService.updateRules(),
  'diagnose.run': () => runDiagnose({
    freeDiskGb: () => scanStorage({ ...cleanupInput(), servers: [] }).freeGb,
    memory: () => servers.memory(), javaInstalled: () => servers.javaInstalled(),
    servers: () => servers.list().map((v) => ({ id: v.id, name: v.name, port: v.port, udp: v.edition === 'bedrock', running: ['running', 'starting'].includes(v.status), javaMajor: v.javaMajor, ramMb: v.ramMb, eula: !!v.eulaAcceptedAt, proxy: ['velocity', 'waterfall', 'bungeecord'].includes(v.loader) })),
    portFree: (port, udp) => (udp ? isUdpPortFree(port) : isPortFree(port)), dataWritable: () => { try { writeFileSync(join(dataDir(), '.write-test'), '1'); unlinkSync(join(dataDir(), '.write-test')); return true } catch { return false } },
    internet: async () => { try { const r = await fetch('https://piston-meta.mojang.com/mc/game/version_manifest_v2.json', { method: 'HEAD', signal: AbortSignal.timeout(6000) }); return r.ok || r.status < 500 } catch { return false } },
    tunnel: () => tunnel.state, sftp: () => ({ enabled: settings.get().sftp.enabled, running: sftpRunning(), port: settings.get().sftp.port, error: sftp?.lastError }),
    firewall: async (id) => ({ supported: firewall.supported, rules: await Promise.all(serverPorts(id).map(async (m) => ({ port: m.port, protocol: m.protocol, present: await firewall.exists(ruleName(id, m.protocol as 'TCP' | 'UDP', m.port)) }))) }),
  }),
  'health.all': () => healthAll(),
  'storage.scan': () => scanStorage(cleanupInput()),
  'storage.cleanup': (ids) => applyCleanup(cleanupInput(), ids),
  'storage.trash': () => trashList(dataDir()),
  'storage.restore': (id) => restoreFromTrash(dataDir(), id),
  'storage.emptyTrash': () => emptyTrash(dataDir(), 0),
  'problems.list': ({ serverId }) => assistant.list(serverId),
  'problems.counts': () => assistant.counts(),
  'problems.fix': ({ serverId, key }) => assistant.fix(serverId, key),
  'problems.ignore': ({ serverId, key }) => assistant.ignore(serverId, key),
  'problems.resolve': ({ serverId, key }) => assistant.resolve(serverId, key),
  'problems.report': ({ serverId, key }) => assistant.report(serverId, key),
  'problems.explainAi': ({ serverId, key }) => assistant.explainAi(serverId, key),
  'problems.preflight': ({ serverId }) => assistant.preflight(serverId),
  'problems.doctor': ({ serverId, action }) => assistant.doctor(serverId, action),
  'problems.db.info': () => assistant.dbInfo(),
  'problems.db.update': () => assistant.dbUpdate(),
  'sftp.status': () => sftp.status(),
  'sftp.setEnabled': async (enabled) => { const n = settings.update({ sftp: { enabled } }); emit('settings.changed', n); await sftp.apply(); return sftp.status() },
  'sftp.setPort': async (port) => {
    if (!Number.isInteger(port) || port < 1024 || port > 65535) throw new Error('Der Port muss zwischen 1024 und 65535 liegen.')
    const n = settings.update({ sftp: { port } }); emit('settings.changed', n); await sftp.apply(); return sftp.status()
  },
  'sftp.setAccess': async (access) => {
    emit('settings.changed', settings.update({ sftp: { access } }))
    return sftp.status()
  },
  'sftp.tailscale': () => sftp.tailscale(true),
  'sftp.users.create': async (a) => { const u = await sftp.users.create(a); sftp.pushStatus(); return u },
  'sftp.users.update': async (a) => {
    const { name, ...patch } = a
    const u = await sftp.users.update(name, patch)
    // Rechte oder Zugang geändert: laufende Verbindungen dieses Benutzers neu aufbauen lassen.
    if (patch.grants || patch.password !== undefined || patch.enabled === false || patch.clearKeys) sftp.kick(name)
    sftp.pushStatus(); return u
  },
  'sftp.users.remove': (name) => { sftp.kick(name); sftp.users.remove(name); sftp.pushStatus() },
  'sftp.generatePassword': () => sftp.generatePassword(),
  'sftp.audit': () => sftp.audit.recent(300),
  'sftp.disconnect': (id) => sftp.disconnect(id),
  // Öffnet TRM-Connect über seinen Link (trm-connect://). Gibt false zurück, wenn kein Programm dafür registriert ist.
  'sftp.openInConnect': async ({ host, port, user }) => {
    if (!/^[\w.:-]{1,253}$/.test(host) || !Number.isInteger(port) || !/^[a-z0-9._-]{1,32}$/.test(user)) throw new Error('Ungültige Verbindungsdaten.')
    try { await extOpenExternal(`trm-connect://connect?protocol=sftp&host=${encodeURIComponent(host)}&port=${port}&user=${encodeURIComponent(user)}`); return true } catch { return false }
  },
  'servers.logs': (id) => servers.logs(id),
  'servers.properties.get': (id) => servers.getProperties(id),
  'servers.properties.set': ({ id, values }) => servers.setProperties(id, values),
  'mods.search': (a) => mods.search(a),
  'mods.installed': (id) => mods.installed(id),
  'mods.install': async ({ id, source, projectId }) => { const r = await mods.install(id, source, projectId); void security.scan(id).catch(() => {}); return r },
  'mods.addFiles': ({ id, paths, force }) => mods.addFiles(id, paths, force),
  'mods.toggle': ({ id, file, enabled }) => mods.toggle(id, file, enabled),
  'mods.remove': ({ id, file }) => mods.remove(id, file),
  'mods.checkUpdates': (id) => mods.checkUpdates(id),
  'mods.update': async ({ id, file }) => {
    // Vor jedem Mod-Update ein Backup, damit sich der Stand wiederherstellen lässt.
    await servers.backupCreate(id, 'vor-mod-update')
    return mods.update(id, file)
  },
  'modpacks.install': (args) =>
    installModpack(
      { create: (t, i) => servers.create(t, i), serverDir: (id) => servers.serverDir(id), remove: (id) => servers.remove(id) },
      args,
      { curseKey: () => secrets.get('curseforge'), progress: (label, percent) => emit('servers.progress', { token: args.token, label, percent }) },
    ),
  'players.list': (id) => servers.playersList(id),
  'players.profile': ({ id, name }) => servers.playerProfile(id, name),
  'players.positions': (id) => servers.playerPositions(id),
  'players.action': ({ id, action, name, arg }) => servers.playerAction(id, action, name, arg),
  'files.list': ({ id, path }) => servers.files(id).list(path),
  'files.read': ({ id, path }) => servers.files(id).read(path),
  'files.write': ({ id, path, content }) => servers.files(id).write(path, content),
  'files.mkdir': ({ id, path }) => servers.files(id).mkdir(path),
  'files.delete': ({ id, path }) => servers.files(id).delete(path),
  'files.rename': ({ id, from, to }) => servers.files(id).rename(from, to),
  'files.unzip': ({ id, path }) => servers.files(id).unzip(path),
  'files.upload': ({ id, dir, paths }) => servers.files(id).upload(dir, paths),
  'servers.softwareStatus': (id) => servers.softwareStatus(id),
  'servers.updateSoftware': (id) => servers.updateSoftware(id),
  'servers.clone': ({ id, name }) => servers.clone(id, name),
  'servers.import': (input) => servers.importFolder(input),
  'servers.setIcon': ({ id, png }) => servers.setIcon(id, png),
  'servers.getIcon': (id) => servers.getIcon(id),
  'worlds.list': (id) => servers.worldsList(id),
  'worlds.setActive': ({ id, name }) => servers.setActiveWorld(id, name),
  'worlds.export': ({ id, name, dest }) => servers.exportWorld(id, name, dest),
  'worlds.import': ({ id, zipPath }) => servers.importWorld(id, zipPath),
  'worlds.reset': ({ id, name }) => servers.resetWorld(id, name),
  'backups.list': (id) => servers.backupsList(id),
  'backups.create': ({ id, label }) => servers.backupCreate(id, label),
  'backups.restore': ({ id, file }) => servers.backupRestore(id, file),
  'backups.delete': ({ id, file }) => servers.backupDelete(id, file),
  'schedules.list': () => scheduler.list(),
  'schedules.save': (t) => {
    servers.recordOf(t.serverId) // Server muss existieren
    return scheduler.upsert(t)
  },
  'schedules.delete': (id) => scheduler.remove(id),
  'stats.history': (id) => servers.statsHistory(id),
  'spark.profiler': ({ id, action }) => servers.command(id, `spark profiler ${action === 'start' ? 'start' : 'stop'}`),
  'notify.discordTest': (id) => notifier.test(servers.view(id)),
  'dialog.open': async ({ filters }) => (await dialog.showOpenDialog(win!, { properties: ['openFile'], filters })).filePaths[0] ?? null,
  'dialog.save': async ({ defaultName }) => (await dialog.showSaveDialog(win!, { defaultPath: defaultName, filters: [{ name: 'ZIP', extensions: ['zip'] }] })).filePath ?? null,
  'dialog.folder': async () => (await dialog.showOpenDialog(win!, { properties: ['openDirectory', 'createDirectory'] })).filePaths[0] ?? null,
  'net.info': async () => ({ publicIp: await publicIp(), localIps: localIps() }),
  'net.join': async (id) => {
    const rec = servers.recordOf(id)
    const entries = tunnel.state.tunnels ?? []
    const java = entries.find((t) => t.key === `java:${id}` && t.status === 'ok')?.address
    const bedrock = entries.find((t) => t.key === `bedrock:${id}` && t.status === 'ok')?.address
    const join = buildJoinInfo(rec, { domain: ddns.get(id), publicIp: await publicIp(), tunnel: java ?? null })
    if (java && join.java) join.java.note = 'Über playit.gg, ohne Portfreigabe'
    if (bedrock) { const m = /^(.+):(\d{2,5})$/.exec(bedrock); if (m) join.bedrock = { address: m[1]!, port: Number(m[2]) } }
    return join
  },
  'net.reach': async (id) => {
    if (servers.statusOf(id) !== 'running') throw new Error('Starte den Server, um die Erreichbarkeit zu prüfen.')
    const ip = await publicIp()
    if (!ip) throw new Error('Die öffentliche IP konnte nicht ermittelt werden. Bist du online?')
    const r = servers.recordOf(id)
    const checks = [checkReachable(ip, r.port, r.edition)]
    if (r.bedrockPort) checks.push(checkReachable(ip, r.bedrockPort, 'bedrock'))
    return Promise.all(checks)
  },
  'net.upnp.status': async () => {
    try { await ensureUpnp() } catch { return { available: false, mapped: [...mapped.values()].flat() } }
    return { available: true, externalIp: (await upnp.externalIp().catch(() => null)) ?? undefined, mapped: [...mapped.values()].flat() }
  },
  'net.upnp.open': async (id) => {
    await ensureUpnp()
    const ip = localIps()[0]
    if (!ip) throw new Error('Keine lokale Netzwerkadresse gefunden.')
    const done: { port: number; protocol: 'TCP' | 'UDP' }[] = []
    for (const m of serverPorts(id)) { await upnp.addMapping(m.port, m.protocol, ip, `TRM-Craft ${servers.recordOf(id).name}`); done.push(m) }
    mapped.set(id, done)
  },
  'net.upnp.close': async (id) => {
    await ensureUpnp()
    for (const m of mapped.get(id) ?? serverPorts(id)) await upnp.deleteMapping(m.port, m.protocol).catch(() => {})
    mapped.delete(id)
  },
  'net.firewall.status': async (id) => ({ supported: firewall.supported, rules: await Promise.all(serverPorts(id).map(async (m) => ({ port: m.port, protocol: m.protocol, present: await firewall.exists(ruleName(id, m.protocol, m.port)) }))) }),
  'net.firewall.add': (id) => firewall.add(id, serverPorts(id).map((m) => ({ proto: m.protocol, port: m.port }))),
  'net.firewall.remove': (id) => firewall.remove(id, serverPorts(id).map((m) => ({ proto: m.protocol, port: m.port }))),
  'net.cf.verify': async () => {
    const t = secrets.get('cloudflare')
    if (!t) return { ok: false, message: 'Es ist kein Cloudflare-Token gespeichert.' }
    try { await new Cloudflare(t).verify(); return { ok: true } } catch (e) { return { ok: false, message: (e as Error).message } }
  },
  'net.domain.get': (id) => ddns.get(id),
  'net.domain.set': ({ id, domain, sub, srv }) => ddns.set(id, domain, sub, srv),
  'net.domain.remove': (id) => ddns.remove(id),
  'net.ddns.run': async () => void (await ddns.tick()),
  'net.tunnel.state': () => tunnel.state,
  // Start und Stopp merken sich die Wahl: Der Agent startet dann mit der App.
  'net.tunnel.start': () => { emit('settings.changed', settings.update({ playit: { enabled: true } })); void tunnel.start(); syncPlayit() },
  'net.tunnel.stop': () => { emit('settings.changed', settings.update({ playit: { enabled: false } })); syncPlayit() },
  'net.tunnel.retry': () => { tunnel.retryTunnels() },
  'net.tunnel.server': ({ id, java, bedrock }) => {
    const cur = settings.get().playit.servers
    emit('settings.changed', settings.update({ playit: { servers: { ...cur, [id]: { java, bedrock } } } }))
    syncPlayit()
  },
  'remote.status': () => remote.status(),
  'remote.pairStart': ({ upload }) => remote.pairStart(upload),
  'remote.pairCancel': () => remote.pairCancel(),
  'remote.claim': ({ siteUrl, code, upload }) => remote.claim(siteUrl, code, upload),
  'remote.devices': () => remote.deviceList(),
  'remote.revoke': (id) => remote.revoke(id),
  'remote.tunnel.setup': ({ domain, sub }) => remote.tunnelSetup(domain, sub),
  'remote.tunnel.start': () => remote.tunnelStart(),
  'remote.tunnel.stop': () => remote.tunnelStop(),
  'remote.tunnel.service': ({ install }) => remote.tunnelService(install),
  'remote.tunnel.remove': () => remote.tunnelRemove(),
  'remote.uploads': () => remote.uploads.history(),
  'remote.undo': (id) => remote.uploads.undo(id),
  'secrets.set': ({ name, value }) => {
    if (!/^(curseforge|cloudflare|anthropic|discord:[a-z0-9][a-z0-9-]{0,39})$/.test(name)) throw new Error('Unbekanntes Geheimnis.')
    if (name.startsWith('discord:') && !isDiscordWebhook(value.trim())) throw new Error('Das ist keine gültige Discord-Webhook-URL.')
    secrets.set(name, value)
  },
  'secrets.has': (name) => /^(curseforge|cloudflare|anthropic|discord:[a-z0-9][a-z0-9-]{0,39})$/.test(name) && secrets.has(name),
  'secrets.delete': (name) => {
    if (!/^(curseforge|cloudflare|anthropic|discord:[a-z0-9][a-z0-9-]{0,39})$/.test(name)) throw new Error('Unbekanntes Geheimnis.')
    secrets.delete(name)
  },
  'shell.openExternal': (url: string) => {
    // Nur https-Links nach außen öffnen.
    if (typeof url === 'string' && url.startsWith('https://')) return extOpenExternal(url)
    throw new Error('Nur https-Links erlaubt')
  },
}

/**
 * Fehlersimulation für die automatischen Tests (nur in nicht gepackten Builds): TRM_SIMULATE="befehl=hang,anderer=fail,dritter=slow:3000".
 * hang: antwortet nie. fail: wirft einen Fehler. slow:N: antwortet N ms später.
 */
const SIM = new Map<string, string>()
if (process.env.TRM_SIMULATE) for (const part of process.env.TRM_SIMULATE.split(',')) { const [k, v] = part.split('='); if (k && v) SIM.set(k.trim(), v.trim()) }
function simulation(command: string): (() => Promise<void>) | null {
  if (app.isPackaged) return null
  const mode = SIM.get(command)
  if (!mode) return null
  if (mode === 'hang') return () => new Promise<void>(() => {})
  if (mode === 'fail') return () => Promise.reject(new Error(`Simulierter Fehler: ${command}`))
  const slow = /^slow:(\d+)$/.exec(mode)
  return slow ? () => new Promise<void>((r) => setTimeout(r, Number(slow[1]))) : null
}

/**
 * Nur für automatische Tests (nicht in der gepackten App): Ersatz für die playit-API und den Agenten.
 * TRM_PLAYIT_API=http://127.0.0.1:PORT, TRM_PLAYIT_AGENT=skript.mjs (wird mit TRM_PLAYIT_NODE gestartet), TRM_PLAYIT_SECRET_FILE=pfad/playit.toml
 */
const TEST_PLAYIT = (() => {
  if (app.isPackaged || !process.env.TRM_PLAYIT_API) return { agent: false, deps: {} }
  allowHost(new URL(process.env.TRM_PLAYIT_API).host)
  const agent = process.env.TRM_PLAYIT_AGENT
  return {
    agent: !!agent,
    deps: {
      apiBase: process.env.TRM_PLAYIT_API,
      secretFile: process.env.TRM_PLAYIT_SECRET_FILE,
      ...(agent ? { command: () => ({ cmd: process.env.TRM_PLAYIT_NODE ?? 'node', args: [agent] }) } : {}),
    },
  }
})()

/**
 * Nur für automatische Tests (nicht in der gepackten App): Erstellen von Servern ohne Internet.
 * TRM_FAKE_INSTALL=1 ersetzt Downloads, Java und die Versionslisten (Vanilla, Paper, Folia, Velocity) durch Attrappen mit Fortschritt.
 */
const FAKE_INSTALL = !app.isPackaged && process.env.TRM_FAKE_INSTALL === '1'
const fakeInstallDeps = FAKE_INSTALL ? (() => {
  const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms))
  const json = (o: unknown) => new Response(JSON.stringify(o))
  return {
    downloadImpl: async (o: { dest: string; onProgress?: (d: number, t: number | null) => void }) => {
      for (const d of [0, 40, 80, 100]) { o.onProgress?.(d, 100); await sleep(120) }
      mkdirSync(join(o.dest, '..'), { recursive: true })
      writeFileSync(o.dest, 'fake-jar')
    },
    ensureJavaImpl: (async (o: { onProgress?: (l: string, p: number | null) => void }) => { o.onProgress?.('Java wird geprüft …', 50); await sleep(120); return 'java' }) as never,
    // Ersatz-Server statt Java: stellt Spieler, RCON und Fehlerzeilen nach (TRM_FAKE_SERVER = Pfad zu fake-mc.mjs).
    ...(process.env.TRM_FAKE_SERVER ? { launcher: (_r: unknown, _j: string, dir: string) => ({ command: process.execPath, args: [process.env.TRM_FAKE_SERVER!], cwd: dir, env: { ...process.env, ELECTRON_RUN_AS_NODE: '1', FAKE_STYLE: 'paper', FAKE_CRASH_IF: join(dir, 'plugins', 'bad.jar') } }) } : {}),
    fetchImpl: (async (input: string | URL | Request) => {
      const u = String(input)
      if (u.includes('version_manifest')) return json({ latest: { release: '1.21.4', snapshot: '1.21.4' }, versions: [{ id: '1.21.4', type: 'release', url: 'https://piston-meta.mojang.com/v.json', releaseTime: '2024-12-03T00:00:00+00:00' }, { id: '1.20.6', type: 'release', url: 'https://piston-meta.mojang.com/v.json', releaseTime: '2024-04-29T00:00:00+00:00' }] })
      if (u.endsWith('/v.json')) return json({ id: '1.21.4', downloads: { server: { url: 'https://piston-data.mojang.com/s.jar', sha1: 'a', size: 1 } }, javaVersion: { majorVersion: 21 } })
      let m = /\/v3\/projects\/(\w+)$/.exec(u); if (m) return json({ versions: { '1.21': ['1.21.4'] } })
      m = /\/v3\/projects\/\w+\/versions\/[^/]+\/builds$/.exec(u); if (m) return json([{ id: 1, channel: 'STABLE', downloads: { 'server:default': { name: 'server.jar', url: 'https://fill-data.papermc.io/x.jar', checksums: { sha256: 'a' } } } }])
      return new Response('{}', { status: 404 })
    }) as typeof fetch,
  }
})() : {}

/**
 * Gleicht den playit-Agenten und seine Tunnel mit den Einstellungen ab:
 * Tunnel für Java/Bedrock je Server (damit Freunde ohne Portfreigabe joinen). SFTP läuft bewusst nicht über playit, sondern über Tailscale.
 */
function syncPlayit() {
  if (!tunnel || !servers || !settings) return
  const cfg = settings.get()
  const ascii = (n: string) => n.normalize('NFKD').replace(/[^\x20-\x7E]/g, '').replace(/[^\w .-]/g, '').trim().slice(0, 24) || 'Server'
  const wanted: WantedTunnel[] = []
  for (const v of servers.list()) {
    const o = cfg.playit.servers[v.id]
    if (!o) continue
    if (o.java && v.edition === 'java') wanted.push({ key: `java:${v.id}`, name: `TRM-Craft Java ${ascii(v.name)}`, kind: 'minecraft-java', localPort: v.port })
    if (o.bedrock && (v.edition === 'bedrock' || v.bedrockPort)) wanted.push({ key: `bedrock:${v.id}`, name: `TRM-Craft Bedrock ${ascii(v.name)}`, kind: 'minecraft-bedrock', localPort: v.edition === 'bedrock' ? v.port : (v.bedrockPort ?? 19132) })
  }
  if (cfg.playit.enabled || wanted.length > 0) void tunnel.ensure()
  else if (tunnel.state.status !== 'stopped') tunnel.stop()
  tunnel.setWanted(wanted)
}

const sftpRunning = () => { try { return sftp.running } catch { return false } }
/** Gesundheitsampel aller Server. */
function healthAll(): Record<string, import('@trm/core').Health> {
  const out: Record<string, import('@trm/core').Health> = {}
  for (const v of servers.list()) {
    const stats = servers.statsHistory(v.id); const last = stats.at(-1)
    const backups = servers.backupsList(v.id)
    out[v.id] = computeHealth({ running: v.status === 'running', crashed: v.status === 'crashed', tps: last?.tps, ramPercent: last && v.ramMb ? (last.ramMb / v.ramMb) * 100 : undefined, problems: servers.problems.list(v.id), lastBackupAt: backups[0]?.created ?? null, backupsKeep: v.backup.keep })
  }
  return out
}

/** Was der Aufräumer über die Server und Ordner wissen muss. */
function cleanupInput(): CleanupInput {
  const runtimes = process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, 'TRM-Craft', 'runtimes') : join(dataDir(), 'runtimes')
  return {
    dataDir: dataDir(), runtimesDir: runtimes, serversDir: join(dataDir(), 'servers'), maxAgeDays: settings.get().storage.maxAgeDays,
    servers: servers.list().map((v) => ({ id: v.id, name: v.name, dir: servers.serverDir(v.id), backupDir: servers.backupDir(v.id), keep: v.backup.keep, running: ['running', 'starting', 'stopping'].includes(v.status), javaMajor: v.javaMajor })),
  }
}

function registerIpc() {
  ipcMain.handle(IPC_CHANNEL, async (event, command: string, args: unknown) => {
    const popupView = popups?.viewOf(event.sender.id) ?? null
    if (!win || (event.sender !== win.webContents && !popupView)) throw new Error('Unerlaubter Absender')
    if (command === 'popup.resize') { if (popupView) popups?.resize(popupView, Number((args as { height: number }).height)); return }
    const h = handlers[command as CommandName]
    if (!h) throw new Error(`Unbekannter Befehl: ${command}`)
    const t0 = Date.now()
    try {
      const sim = simulation(command)
      if (sim) await sim()
      return await h(args)
    } catch (e) {
      // Fehlgeschlagene Befehle protokollieren (ohne Argumente, die Geheimnisse enthalten könnten).
      if (command !== 'app.log') writeLog('main', 'WARN', `Befehl ${command} fehlgeschlagen: ${e instanceof Error ? e.message : String(e)}`)
      throw e
    } finally {
      const ms = Date.now() - t0
      if (ms > 8000 && command !== 'app.log') writeLog('main', 'WARN', `Befehl ${command} war langsam: ${ms} ms`)
    }
  })
}

function setupSecurity() {
  const csp = [
    "default-src 'self'",
    "script-src 'self'" + (DEV_URL ? " 'unsafe-inline'" : ''),
    "style-src 'self' 'unsafe-inline'",
    "img-src 'self' data: https://mc-heads.net https://cdn.modrinth.com https://crafatar.com https://media.forgecdn.net https://hangarcdn.papermc.io",
    "font-src 'self' data:",
    "connect-src 'self'" + (DEV_URL ? ` ${DEV_URL.replace('http', 'ws')} ${DEV_URL}` : ''),
  ].join('; ')
  session.defaultSession.webRequest.onHeadersReceived((details, cb) => {
    cb({ responseHeaders: { ...details.responseHeaders, 'Content-Security-Policy': [csp] } })
  })
  session.defaultSession.webRequest.onErrorOccurred((d) => { if (d.error !== 'net::ERR_ABORTED') writeLog('main', 'WARN', `Netzwerkanfrage fehlgeschlagen: ${d.error} ${d.method} ${d.url.slice(0, 160)}`) })
  session.defaultSession.webRequest.onCompleted((d) => { if (d.statusCode >= 400) writeLog('main', 'WARN', `Netzwerkanfrage ${d.statusCode}: ${d.method} ${d.url.slice(0, 160)}`) })
  session.defaultSession.setPermissionRequestHandler((_wc, _perm, cb) => cb(false))
}

function createSplash() {
  splash = new BrowserWindow({
    width: 420,
    height: 300,
    frame: false,
    // Opak statt durchsichtig: Transparente Fenster flackern unter Windows (Grafiktreiber), und der Schatten war nur Zierde.
    backgroundColor: '#0B0E11',
    resizable: false,
    alwaysOnTop: true,
    show: false,
    webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false },
  })
  splash.loadFile(join(__dirname, 'splash.html'))
  splash.once('ready-to-show', () => splash?.show())
}

/** Protokolliert alles, was zu einer leeren Seite führen kann, und schaltet DevTools frei (Strg+Umschalt+I, F12 oder TRM_DEBUG=1). */
const rendererCrashes: number[] = []
function attachDiagnostics(w: BrowserWindow) {
  const wc = w.webContents
  wc.on('render-process-gone', (_e, d) => {
    writeLog('main', 'ERROR', `Renderer-Prozess beendet: ${d.reason} (Code ${d.exitCode})`)
    if (d.reason === 'clean-exit') return
    recordCrash('Oberfläche', `Renderer beendet: ${d.reason} (Code ${d.exitCode})`)
    // Selbstheilung: Seite neu laden statt leer stehen zu lassen (höchstens 3-mal pro Minute).
    rendererCrashes.push(Date.now())
    if (rendererCrashes.filter((t) => Date.now() - t < 60_000).length <= 3 && !w.isDestroyed()) setTimeout(() => { if (!w.isDestroyed()) wc.reload() }, 300)
  })
  wc.on('did-fail-load', (_e, code, desc, url, isMain) => { if (code !== -3) writeLog('main', 'ERROR', `Laden fehlgeschlagen${isMain ? '' : ' (Teilressource)'}: ${desc} (${code}) ${url}`) })
  // Wächter im Hauptprozess: Steht 10 s nach dem Laden nichts im Fenster (kein Menü, kein Startbild, keine Fehlermeldung), wird neu geladen.
  let blankReloads = 0
  wc.on('did-finish-load', () => {
    setTimeout(async () => {
      if (w.isDestroyed()) return
      try {
        const alive = await wc.executeJavaScript(`!!document.querySelector('nav, [data-boot], [role="alert"], [role="dialog"]')`)
        if (!alive && blankReloads < 2) { blankReloads++; writeLog('main', 'ERROR', `Oberfläche war 10 s nach dem Laden leer: Seite wird neu geladen (${blankReloads}/2)`); wc.reload() }
      } catch (e) { writeLog('main', 'WARN', `Wächter konnte die Oberfläche nicht prüfen: ${e instanceof Error ? e.message : String(e)}`) }
    }, 10_000)
  })
  wc.on('did-finish-load', () => writeLog('main', 'INFO', `Oberfläche geladen (${wc.getURL().replace(/^file:\/\/\/.*[\\/]/, '')})`))
  wc.on('unresponsive', () => writeLog('main', 'WARN', 'Oberfläche reagiert nicht'))
  wc.on('responsive', () => writeLog('main', 'INFO', 'Oberfläche reagiert wieder'))
  wc.on('preload-error', (_e, path, err) => writeLog('main', 'ERROR', `Preload-Fehler ${path}: ${err.message}`))
  // Konsole der Oberfläche (Warnungen und Fehler, darunter window.onerror, unhandledrejection, Error-Boundaries, fehlgeschlagene Chunks).
  wc.on('console-message', (_e, level, message, line, source) => {
    if (level >= 2) writeLog('renderer', level >= 3 ? 'ERROR' : 'WARN', `${message} (${String(source).replace(/^.*[\\/]/, '')}:${line})`)
  })
  wc.on('before-input-event', (e, input) => {
    if (input.type !== 'keyDown') return
    if (input.key === 'F12' || (input.control && input.shift && input.key.toLowerCase() === 'i')) { e.preventDefault(); wc.toggleDevTools() }
  })
  if (process.env.TRM_DEBUG === '1') wc.once('did-finish-load', () => wc.openDevTools({ mode: 'detach' }))
}

function createWindow() {
  win = new BrowserWindow({
    width: 1280,
    height: 800,
    minWidth: 900,
    minHeight: 600,
    frame: false,
    show: false,
    backgroundColor: '#0B0E11',
    title: 'TRM-Craft',
    icon: join(__dirname, '../build/icon.png'),
    webPreferences: {
      preload: join(__dirname, 'preload.cjs'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
      webSecurity: true,
    },
  })

  attachDiagnostics(win)
  win.webContents.setWindowOpenHandler(({ url }) => {
    if (url.startsWith('https://')) extOpenExternal(url)
    return { action: 'deny' }
  })
  win.webContents.on('will-navigate', (e, url) => {
    if (!isAllowedUrl(url)) e.preventDefault()
  })
  win.on('maximize', () => emit('window.maximized', true))
  win.on('unmaximize', () => emit('window.maximized', false))
  // Das Hauptfenster erscheint erst, wenn es gemalt hat UND die Oberfläche meldet, dass sie fertig gerendert ist.
  // Danach liegt es kurz unter dem Startfenster. Erst dann verschwindet dieses: kein Durchblitzen des Desktops.
  let painted = false
  let uiReady = false
  let shown = false
  const startedAt = Date.now()
  const reveal = () => {
    if (shown || !painted || !uiReady) return
    shown = true
    // Das Startfenster mindestens kurz zeigen, damit die Logo-Animation lesbar bleibt.
    setTimeout(() => {
      win?.show()
      setTimeout(() => { splash?.close(); splash = null }, 180)
    }, Math.max(0, 1100 - (Date.now() - startedAt)))
  }
  win.once('ready-to-show', () => { painted = true; reveal() })
  onUiReady = () => { uiReady = true; reveal() }
  // Sicherheitsnetz: Meldet die Oberfläche sich nicht, erscheint das Fenster trotzdem.
  setTimeout(() => { uiReady = true; painted = true; reveal() }, 8000)
  win.on('close', (e) => {
    // Mit aktivem Hintergrundbetrieb nur ins Tray, damit Server weiterlaufen.
    if (!quitting && settings.get().runInBackground) {
      e.preventDefault()
      win?.hide()
    }
  })
  win.on('closed', () => { win = null; if (!quitting && !settings.get().runInBackground) app.quit() })

  if (DEV_URL) win.loadURL(DEV_URL)
  else win.loadFile(join(__dirname, 'ui', 'index.html'))
}

/** Startet die Absturz-Überwachung. Gibt die Version zurück, von der zurückgerollt wurde. */
async function runCrashGuard(): Promise<string | undefined> {
  const action = onStart(loadGuard(), app.getVersion())
  saveGuard(action.state)
  if (action.type === 'rollback' && app.isPackaged) {
    try {
      await rollbackTo(action.target)
      return undefined // App beendet sich, der Installer übernimmt
    } catch {
      // Rollback nicht möglich (offline?): normal weiterstarten.
    }
  }
  setTimeout(() => saveGuard(onHealthy(loadGuard() ?? action.state)), HEALTHY_AFTER_MS)
  const notice = action.state.rollbackNotice
  if (notice) {
    saveGuard({ ...action.state, rollbackNotice: null })
    return notice
  }
  return undefined
}

/** Hält einen Absturz für den Start danach fest: Die App zeigt dann einen Bericht zum Kopieren (ohne persönliche Pfade). */
function recordCrash(kind: string, text: string) {
  try { saveCrash(crashFile(dataDir()), { when: new Date().toISOString(), version: app.getVersion(), platform: `${process.platform} ${process.arch}`, kind, text: redact(text, homedir(), userInfo().username) }) } catch { /* ignorieren */ }
}
process.on('uncaughtException', (e) => { writeLog('main', 'ERROR', `Unbehandelter Fehler: ${e.stack ?? e.message}`); recordCrash('Hauptprozess', e.stack ?? e.message) })
process.on('unhandledRejection', (e) => writeLog('main', 'ERROR', `Unbehandelte Zusage: ${e instanceof Error ? (e.stack ?? e.message) : String(e)}`))

// Grafikprozess überwachen. Stürzt er wiederholt ab, flackert die Oberfläche oft grün oder bunt. Dann schaltet die App die Beschleunigung selbst ab.
const gpuCrashes: number[] = []
const gpuLog = (msg: string) => {
  try {
    const dir = join(dataDir(), 'logs')
    mkdirSync(dir, { recursive: true })
    appendFileSync(join(dir, 'gpu.log'), `${new Date().toISOString()} ${msg}\n`)
  } catch { /* Logging darf nie stören */ }
}
app.on('child-process-gone', (_e, d) => {
  gpuLog(`Prozess beendet: ${d.type} (${d.reason}, Code ${d.exitCode})`)
  if (d.type !== 'GPU') return
  gpuCrashes.push(Date.now())
  const recent = gpuCrashes.filter((t) => Date.now() - t < 120_000)
  if (recent.length >= 3 && settings?.get().hardwareAcceleration) {
    gpuLog('Grafikprozess stürzt wiederholt ab: Grafikbeschleunigung wird abgeschaltet, die App startet neu.')
    settings.update({ hardwareAcceleration: false })
    if (settings.get().notifications.desktop) new Notification({ title: 'TRM-Craft', body: 'Der Grafikprozess ist wiederholt abgestürzt. Die Grafikbeschleunigung wurde abgeschaltet, die App startet neu.' }).show()
    app.relaunch()
    app.quit()
  }
})

app.whenReady().then(async () => {
  // Nur für Tests unter Linux (ohne Schlüsselbund). Im gepackten Windows-Build ist dieser Schalter wirkungslos.
  if (!app.isPackaged && process.platform === 'linux' && process.env.TRM_TEST_WEAK_ENCRYPTION === '1') safeStorage.setUsePlainTextEncryption(true)
  settings = new SettingsStore(settingsFile())
  gpuLog(`Start v${app.getVersion()}, Grafik: ${JSON.stringify(app.getGPUFeatureStatus())}`)
  writeLog('main', 'INFO', `Start v${app.getVersion()} (${process.platform}, Electron ${process.versions.electron})`)
  const rolledBackFrom = await runCrashGuard()
  notifier = new Notifier({
    desktopEnabled: () => settings.get().notifications.desktop,
    webhook: (id) => secrets.get(`discord:${id}`),
    log: (id, line) => emit('servers.log', { id, line }),
  })
  servers = new ServerManager({
    ...fakeInstallDeps,
    dataDir: dataDir(),
    // Java liegt lokal (nicht im Roaming-Ordner) und braucht keine Admin-Rechte.
    runtimesDir: process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, 'TRM-Craft', 'runtimes') : undefined,
    emit: (e, p) => {
      emit(e, p)
      if (e === 'problems.new') assistant?.onNew(p as never)
      remote?.forward(e, p)
      if (e === 'servers.status') {
        const v = p as ServerView
        notifier.onStatus(v)
        // Joins, Abstürze usw. gehen immer an die Webseite (ohne Abo).
        for (const ev of diffServerEvents(eventPrev.get(v.id), { status: v.status, players: v.players })) {
          remote?.forward('servers.event', { id: v.id, name: v.name, kind: ev.type, player: 'player' in ev ? ev.player : undefined, detail: ev.type === 'crashed' ? v.lastCrash?.message : undefined })
        }
        eventPrev.set(v.id, { status: v.status, players: v.players })
      }
    },
    onLowTps: (id, tps) => {
      const s = servers.view(id)
      if (s.notify.desktop && settings.get().notifications.desktop) new Notification({ title: 'TRM-Craft', body: `${s.name}: Die TPS sind niedrig (${tps}).` }).show()
    },
  })
  ddns = new Ddns({ file: join(dataDir(), 'domains.json'), token: () => secrets.get('cloudflare'), publicIp: () => publicIp(), portOf: (id) => { try { return servers.recordOf(id).port } catch { return null } } })
  tunnel = new PlayitTunnel({
    // Der Agent liegt lokal (nicht im Roaming-Ordner): %LOCALAPPDATA%\TRM-Craft\tools\playit
    dir: process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, 'TRM-Craft', 'tools', 'playit') : join(dataDir(), 'tools', 'playit'),
    emit: (s) => {
      emit('net.tunnel', s); sftp?.pushStatus()
      // Fehler des Tunnels auch dem Error-Assistenten melden (Meldungen der App tragen das Präfix [TRM-Craft]).
      const bad = s.error ?? s.tunnels?.find((t) => t.status === 'error' || t.status === 'needs-premium')?.message
      if (bad && servers) servers.feedProblems('_app', [`[TRM-Craft] ${s.error ? `playit Agent: ${bad}` : `Tunnel wurde von playit.gg abgelehnt (${bad})`}`])
    },
    // Der Schlüssel des Agenten wird zusätzlich verschlüsselt im Windows-Schlüsselspeicher (DPAPI) abgelegt.
    vault: { get: () => secrets.get('playit-secret'), set: (v) => secrets.set('playit-secret', v) },
    // Beim ersten Start den Verbindungslink automatisch im Browser öffnen (nur Links auf playit.gg kommen hier an).
    openUrl: (u) => { if (!TEST_PLAYIT.agent) void extOpenExternal(u).catch(() => {}) },
    ...TEST_PLAYIT.deps,
  })
  scheduler = new Scheduler(
    join(dataDir(), 'schedules.json'),
    {
      restart: (id, warn) => servers.restartWithWarning(id, warn),
      backup: async (id) => void (await servers.backupCreate(id, 'geplant')),
      command: (id, c) => { if (servers.statusOf(id) === 'running') servers.command(id, c) },
      announce: (id, m) => { if (servers.statusOf(id) === 'running') servers.command(id, `say ${m.replace(/[\r\n]/g, ' ')}`) },
    },
    Date.now,
    (task, e) => emit('servers.log', { id: task.serverId, line: `[TRM-Craft] Geplante Aufgabe „${task.name}“ fehlgeschlagen: ${(e as Error).message}` }),
  )
  secrets = new SecretStore(join(dataDir(), 'secrets.json'), {
    isAvailable: () => safeStorage.isEncryptionAvailable(),
    encrypt: (p) => safeStorage.encryptString(p),
    decrypt: (d) => safeStorage.decryptString(d),
  })
  mods = new ModManager({ servers, curseKey: () => secrets.get('curseforge') })
  securityService = new SecurityService({ curseKey: () => secrets.get('curseforge'), defender: settings.get().security.defender, rulesFile: join(dataDir(), 'security-rules.json') })
  security = new SecurityHost({ service: securityService, servers, settings: () => settings.get(), notify: (title, body) => (process.env.TRM_FAKE_SERVER ? undefined : new Notification({ title, body }).show()) })
  assistant = new AssistantHost({
    servers, mods, settings: () => settings.get(), secrets: () => secrets, appVersion: app.getVersion(),
    stableMs: FAKE_INSTALL ? Number(process.env.TRM_DOCTOR_STABLE_MS ?? 1500) : undefined,
    emit: (e, p) => emit(e, p),
    notify: (title, body) => (process.env.TRM_FAKE_SERVER ? undefined : new Notification({ title, body }).show()),
    fixer: {
      recordOf: (id) => servers.recordOf(id), status: (id) => servers.statusOf(id), update: (id, patch) => servers.update(id, patch),
      setProperties: (id, v) => servers.setProperties(id, v), serverDir: (id) => servers.serverDir(id), fixJava: (id, major) => servers.fixJava(id, major),
      javaRepair: () => servers.javaRepair(), restart: (id) => servers.restart(id), systemMemory: () => servers.memory(),
      findFreePort: (from, udp, taken) => findFreePort(from, new Set(taken), (p) => (udp ? isUdpPortFree(p) : isPortFree(p))),
      usedPorts: () => servers.list().map((v) => v.port),
      installed: (id) => mods.installed(id), toggle: (id, file, enabled) => mods.toggle(id, file, enabled),
      searchMod: async (id, query) => (await mods.search({ source: 'modrinth', serverId: id, kind: LOADER_INFO[servers.recordOf(id).loader].extFolder === 'plugins' ? 'plugin' : 'mod', query, offset: 0 })).hits.map((h) => ({ id: h.id, source: 'modrinth' as const, slug: h.slug, title: h.title })),
      installMod: (id, source, projectId) => mods.install(id, source, projectId),
      addFirewall: async (id) => { const rules = serverPorts(id).map((m) => ({ proto: m.protocol as 'TCP' | 'UDP', port: m.port })); await firewall.add(id, rules) },
      openExternal: (u) => { void extOpenExternal(u) }, startDoctor: (id) => assistant.doctorStart(id),
    },
  })
  sftp = new SftpHost({
    dir: dataDir(),
    settings: () => settings.get(),
    patchSettings: (p) => { const n = settings.update(p); emit('settings.changed', n); return n },
    secrets: () => secrets,
    servers: () => servers.list().map((v) => ({ id: v.id, name: v.name, dir: servers.serverDir(v.id), status: v.status })),
    emit: (e, p) => emit(e, p),
    onModUploaded: (id, file) => { void security.scan(id, [file]).catch(() => {}) },
  })
  remote = new RemoteHost({
    dir: dataDir(), appVersion: app.getVersion(),
    settings: () => settings.get(),
    patchSettings: (p) => { const n = settings.update(p); emit('settings.changed', n); return n },
    secrets: () => secrets, emit,
    exec: (c, a) => Promise.resolve(handlers[c](a)),
    known: isCommand, summaries,
    restore: (id, file) => servers.backupRestore(id, file),
    log: (m) => console.log(`[remote] ${m}`),
    uploadServer: (id): UploadServer | null => {
      try {
        const rec = servers.recordOf(id)
        const dir = servers.serverDir(id)
        return {
          rec, dir, name: rec.name, levelName: () => activeWorld(dir),
          get running() { return ['running', 'starting'].includes(servers.statusOf(id)) },
          backup: async (label) => (await servers.backupCreate(id, label)).file,
          restart: (sec) => servers.restartWithWarning(id, sec),
        }
      } catch { return null }
    },
  })
  // Vor Updates/Beenden: Spieler warnen und Server sauber stoppen. Danach laufen sie von selbst wieder an.
  registerShutdownHook({ name: 'servers', activeCount: () => servers.activeCount(), announce: (s) => servers.announce(s), stop: ({ resume }) => servers.shutdownAll(resume) })
  updater = new UpdaterService(() => settings.get(), (s) => emit('updater.state', s), rolledBackFrom, () => servers.list().reduce((n, v) => n + v.players.length, 0))
  setupSecurity()
  registerIpc()
  createSplash()
  createWindow()
  popups = new Popups({ preload: join(__dirname, 'preload.cjs'), indexHtml: join(__dirname, 'ui', 'index.html'), devUrl: DEV_URL, onLog: (m) => writeLog('main', 'WARN', `Popup ${m}`) })
  trayCtl = new TrayController(join(__dirname, 'tray'), {
    onLeftClick: (b) => popups?.toggle('flyout', b),
    onRightClick: (b) => popups?.toggle('menu', b),
    onDoubleClick: () => { popups?.hideAll(); showMain() },
  })
  setInterval(() => trayCtl?.update(trayStatus()), 2000)
  trayCtl.update(trayStatus())
  applyShortcut()
  setTimeout(() => { popups?.warm('menu'); popups?.warm('flyout') }, 4000)
  if (rolledBackFrom && settings.get().notifications.desktop)
    new Notification({ title: 'TRM-Craft', body: `Version ${rolledBackFrom} ist abgestürzt. Die vorherige Version wurde wiederhergestellt.` }).show()
  setTimeout(() => void updater.check(), 8_000)
  void servers.resume().then(() => servers.armSleepAll())
  servers.startMonitoring()
  ddns.start()
  void remote.apply()
  void sftp.apply()
  // Papierkorb nach 7 Tagen leeren; mit „automatisch aufräumen“ täglich nur sichere Dinge (alte Backups, Logs, Cache …) in den Papierkorb.
  const housekeeping = () => {
    try {
      emptyTrash(dataDir(), 7)
      if (settings.get().storage.autoCleanup) { const i = cleanupInput(); applyCleanup(i, scanStorage(i).items.filter((x) => !x.risky && x.kind !== 'duplicate-mod').map((x) => x.id)) }
    } catch (e) { writeLog('main', 'WARN', `Aufräumen fehlgeschlagen: ${e instanceof Error ? e.message : String(e)}`) }
  }
  setTimeout(housekeeping, 60_000); setInterval(housekeeping, 24 * 3600_000)
  syncPlayit()
  scheduler.start()
  stopUsage = startUsageSampler((u) => { if ((win && win.isVisible() && !win.isMinimized()) || popups?.anyVisible()) emit('system.usage', u) })
})

app.on('before-quit', (e) => {
  if (quitting) return
  quitting = true
  globalShortcut.unregisterAll()
  popups?.destroy(); trayCtl?.destroy()
  e.preventDefault()
  scheduler?.stop()
  servers?.stopMonitoring()
  ddns?.stop()
  void remote?.shutdown()
  void sftp?.shutdown()
  stopUsage?.()
  tunnel?.stop()
  // Server sauber stoppen, dann endgültig beenden.
  Promise.all([stopAll(), upnpCleanup()]).finally(() => app.quit())
})

app.on('second-instance', () => {
  if (win) {
    if (win.isMinimized()) win.restore()
    win.focus()
  }
})

app.on('window-all-closed', () => {
  if (!settings.get().runInBackground) app.quit()
})
