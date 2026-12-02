import { create } from 'zustand'
import { defaultSettings, mergeSettings, type AppInfo, type DeepPartial, type ProgressEvent, type ServerView, type Settings, type StatsSample, type TunnelState, type RemoteStatus, type DeviceInfo, type SystemUsage, type UploadRecord, type UpdaterState, type SftpStatus, type Problem, type DoctorState, type Health } from '@trm/core'
import { invoke, onEvent } from './bridge'

const LOG_CAP = 1500

export type Page = 'dashboard' | 'settings' | 'server' | 'updates' | 'problems' | 'diagnose' | 'storage' | 'security'
export type ServerTab = 'console' | 'players' | 'files' | 'worlds' | 'backups' | 'schedules' | 'perf' | 'network' | 'mods' | 'settings'

interface State {
  ready: boolean
  settings: Settings
  info: AppInfo | null
  updater: UpdaterState | null
  dismissedVersion: string | null
  servers: Record<string, ServerView>
  logs: Record<string, string[]>
  progress: Record<string, ProgressEvent>
  stats: Record<string, StatsSample[]>
  tunnel: TunnelState
  /** Zustand des SFTP-Servers (null, bis er geladen ist). */
  sftp: SftpStatus | null
  /** Error-Assistent: offene Probleme je Server (`_app` = allgemein), das zuletzt neu erkannte (Karte unten rechts) und der Mod-Doktor. */
  problems: Record<string, Problem[]>
  problemCounts: Record<string, number>
  newProblem: Problem | null
  doctor: DoctorState | null
  /** Einstellungen öffnen auf diesem Bereich. */
  settingsSection: string | null
  /** Gesundheitsampel je Server. */
  health: Record<string, Health>
  loadHealth: () => Promise<void>
  loadProblems: (scope?: string) => Promise<void>
  dismissNewProblem: () => void
  setSettingsSection: (s: string | null) => void
  /** Zählt hoch, wenn per SFTP Dateien geändert wurden: Mod- und Dateilisten laden dann neu. */
  sftpTick: number
  remote: RemoteStatus | null
  devices: DeviceInfo[]
  usage: SystemUsage | null
  uploads: UploadRecord[]
  page: Page
  selected: string | null
  wizardOpen: boolean
  packOpen: boolean
  paletteOpen: boolean
  serverTab: ServerTab
  toast: string | null
  dismiss: (v: string) => void
  setPage: (p: Page) => void
  openServer: (id: string) => void
  /** Öffnet einen Reiter des gewählten (oder ersten) Servers, wie ihn die Seitenleiste anbietet. */
  navTab: (tab: ServerTab) => void
  setWizard: (open: boolean) => void
  setPack: (open: boolean) => void
  setPalette: (open: boolean) => void
  setServerTab: (t: ServerTab) => void
  notify: (msg: string) => void
  update: (patch: DeepPartial<Settings>) => Promise<void>
  init: () => Promise<void>
  /** Lädt Einstellungen, App-Info, Update-Stand und Serverliste. Jeder Teil darf einzeln scheitern, die Oberfläche startet trotzdem. */
  loadCore: () => Promise<void>
  bootError: string | null
}

let initStarted = false

export const useStore = create<State>((set, get) => ({
  ready: false,
  bootError: null,
  settings: defaultSettings,
  info: null,
  updater: null,
  dismissedVersion: null,
  servers: {},
  logs: {},
  progress: {},
  stats: {},
  tunnel: { status: 'stopped', lines: [] },
  sftp: null,
  problems: {},
  problemCounts: {},
  newProblem: null,
  doctor: null,
  settingsSection: null,
  health: {},
  sftpTick: 0,
  remote: null,
  devices: [],
  usage: null,
  uploads: [],
  page: 'dashboard',
  selected: null,
  wizardOpen: false,
  packOpen: false,
  paletteOpen: false,
  serverTab: 'console',
  toast: null,
  dismiss: (v) => set({ dismissedVersion: v }),
  loadProblems: async (scope) => {
    try {
      const counts = await invoke('problems.counts')
      set({ problemCounts: counts })
      const scopes = scope ? [scope] : Object.keys(counts)
      const lists = await Promise.all(scopes.map(async (sc) => [sc, await invoke('problems.list', { serverId: sc })] as const))
      set((s) => ({ problems: { ...s.problems, ...Object.fromEntries(lists) } }))
    } catch { /* der Assistent ist nicht kritisch */ }
  },
  loadHealth: async () => { try { set({ health: await invoke('health.all') }) } catch { /* nicht kritisch */ } },
  dismissNewProblem: () => set({ newProblem: null }),
  setSettingsSection: (settingsSection) => set({ settingsSection }),
  setPage: (page) => set({ page }),
  openServer: (id) => set({ page: 'server', selected: id, serverTab: 'console' }),
  navTab: (tab) => {
    const st = get()
    const id = st.selected && st.servers[st.selected] ? st.selected : (Object.values(st.servers).sort((a, b) => a.createdAt.localeCompare(b.createdAt))[0]?.id ?? null)
    // Auch ohne Server öffnet sich die Seite (mit leerem Zustand), statt dass der Klick still ins Leere geht.
    set({ page: 'server', selected: id, serverTab: tab })
  },
  setWizard: (wizardOpen) => set({ wizardOpen }),
  setPack: (packOpen) => set({ packOpen }),
  setPalette: (paletteOpen) => set({ paletteOpen }),
  setServerTab: (serverTab) => set({ serverTab }),
  notify: (toast) => {
    set({ toast })
    setTimeout(() => get().toast === toast && set({ toast: null }), 5000)
  },
  update: async (patch) => {
    set((s) => ({ settings: mergeSettings(s.settings, patch) }))
    set({ settings: await invoke('settings.update', patch) })
  },
  loadCore: async () => {
    const errors: string[] = []
    // Jeder Aufruf hat ein Zeitlimit (siehe bridge.ts) und fällt bei Fehlern auf einen sicheren Wert zurück.
    const take = async <T,>(name: string, fn: () => Promise<T>): Promise<T | undefined> => {
      try { return await fn() } catch (e) { errors.push(`${name}: ${e instanceof Error ? e.message : String(e)}`); return undefined }
    }
    const [settings, info, updater, list] = await Promise.all([take('Einstellungen', () => invoke('settings.get')), take('App-Info', () => invoke('app.info')), take('Update-Stand', () => invoke('updater.getState')), take('Serverliste', () => invoke('servers.list'))])
    if (errors.length) console.error(`Start: ${errors.join(' | ')}`)
    set((s) => ({
      settings: settings ?? s.settings,
      info: info ?? s.info,
      updater: updater ?? s.updater,
      servers: list ? Object.fromEntries(list.map((v) => [v.id, v])) : s.servers,
      // Ohne Serverliste wissen wir nicht, ob es Server gibt: Fehler zeigen statt „Noch kein Server“ zu behaupten.
      bootError: list ? null : errors.join('\n'),
      ready: true,
    }))
  },
  init: async () => {
    // Nur einmal: Ein zweiter Aufruf (z. B. React-StrictMode im Entwicklungsmodus) würde jeden Event-Listener doppelt anlegen.
    if (initStarted) return
    initStarted = true
    void get().loadCore()
    onEvent('settings.changed', (s) => set({ settings: s }))
    onEvent('updater.state', (u) => set({ updater: u }))
    onEvent('app.navigate', (n) => { if (n.page === 'server' && n.id) get().openServer(n.id); else get().setPage(n.page) })
    onEvent('servers.status', (v) => set((s) => ({ servers: { ...s.servers, [v.id]: v } })))
    onEvent('servers.removed', (id) =>
      set((s) => {
        const { [id]: _, ...rest } = s.servers
        return { servers: rest, page: s.selected === id ? 'dashboard' : s.page, selected: s.selected === id ? null : s.selected }
      }),
    )
    // Konsolenzeilen werden gesammelt und alle 100 ms in einem Schritt eingefügt. Das spart bei vielen Zeilen (Serverstart) Rechenzeit.
    const pending = new Map<string, string[]>()
    let timer: ReturnType<typeof setTimeout> | null = null
    const flush = () => {
      timer = null
      const batch = [...pending]
      pending.clear()
      set((s) => {
        const logs = { ...s.logs }
        for (const [id, add] of batch) {
          const cur = logs[id] ?? []
          const all = cur.length + add.length > LOG_CAP ? [...cur, ...add].slice(-LOG_CAP) : [...cur, ...add]
          logs[id] = all
        }
        return { logs }
      })
    }
    onEvent('servers.log', ({ id, line }) => {
      const list = pending.get(id) ?? []
      list.push(line)
      pending.set(id, list)
      if (!timer) timer = setTimeout(flush, 100)
    })
    onEvent('servers.stats', ({ id, sample }) => set((s) => ({ stats: { ...s.stats, [id]: [...(s.stats[id] ?? []).slice(-359), sample] } })))
    onEvent('net.tunnel', (tunnel) => set({ tunnel }))
    onEvent('sftp.status', (sftp) => set({ sftp }))
    onEvent('problems.changed', ({ scope }) => { void get().loadProblems(scope) })
    onEvent('problems.new', (p) => { set({ newProblem: p }); void get().loadProblems(p.serverId) })
    onEvent('problems.doctor', (doctor) => set({ doctor }))
    void get().loadProblems()
    invoke('sftp.status').then((sftp) => set({ sftp })).catch(() => {})
    // Dateien per SFTP geändert: Listen neu laden, Mods melden, bei laufendem Server nach einem Neustart fragen (gesammelt, höchstens einmal je Server).
    const changes = new Map<string, { name: string; files: Set<string>; mods: boolean; timer: ReturnType<typeof setTimeout> }>()
    onEvent('sftp.change', (ev) => {
      set((s) => ({ sftpTick: s.sftpTick + 1 }))
      if (ev.isMod && !ev.needsRestart) get().notify(`„${ev.rel.split('/').pop()}“ wurde per SFTP hochgeladen und steht jetzt im Mod-Bereich.`)
      if (!ev.needsRestart) return
      const cur = changes.get(ev.serverId) ?? { name: ev.serverName, files: new Set<string>(), mods: false, timer: setTimeout(() => {}, 0) }
      clearTimeout(cur.timer)
      cur.files.add(ev.rel.split('/').pop() ?? ev.rel)
      cur.mods ||= ev.isMod
      cur.timer = setTimeout(() => {
        changes.delete(ev.serverId)
        const list = [...cur.files].slice(0, 5).join(', ') + (cur.files.size > 5 ? ' …' : '')
        const text = `Per SFTP wurde geändert: ${list}.\nDer Server „${cur.name}“ läuft und braucht einen Neustart, damit ${cur.mods ? 'die neue Mod oder das Plugin' : 'die Änderung'} wirkt.\n\nJetzt neu starten?`
        if (window.confirm(text)) void invoke('servers.restart', ev.serverId).catch((e: Error) => get().notify(e.message))
        else get().notify(`Hinweis: „${cur.name}“ muss neu gestartet werden, damit die Änderung wirkt.`)
      }, 3000)
      changes.set(ev.serverId, cur)
    })
    invoke('net.tunnel.state').then((tunnel) => set({ tunnel })).catch(() => {})
    const loadDevices = () => invoke('remote.devices').then((devices) => set({ devices })).catch(() => {})
    onEvent('system.usage', (usage) => set({ usage }))
    onEvent('remote.status', (remote) => { set({ remote }); void loadDevices() })
    void loadDevices()
    onEvent('remote.upload', (u) => set((s) => ({ uploads: [u, ...s.uploads.filter((x) => x.id !== u.id)].slice(0, 200) })))
    invoke('remote.status').then((remote) => set({ remote })).catch(() => {})
    invoke('remote.uploads').then((uploads) => set({ uploads })).catch(() => {})
    onEvent('servers.progress', (p) => set((s) => ({ progress: { ...s.progress, [p.token]: p } })))
  },
}))

/** Lädt den Log-Puffer eines Servers (beim Öffnen der Konsole). */
export async function loadLogs(id: string) {
  const lines = await invoke('servers.logs', id)
  useStore.setState((s) => ({ logs: { ...s.logs, [id]: lines } }))
}

export async function loadStats(id: string) {
  const h = await invoke('stats.history', id)
  useStore.setState((s) => ({ stats: { ...s.stats, [id]: h } }))
}
