import { create } from 'zustand'
import { defaultSettings, mergeSettings, type AppInfo, type DeepPartial, type ProgressEvent, type ServerView, type Settings, type StatsSample, type TunnelState, type RemoteStatus, type DeviceInfo, type SystemUsage, type UploadRecord, type UpdaterState, type SftpStatus, type Problem, type DoctorState, type Health } from '@trm/core'
import { askConfirm } from './ask'
import { invoke, onEvent } from './bridge'

const LOG_CAP = 1500
/** So viele Fortschrittsanzeigen merken wir uns höchstens (jeder Vorgang hat eine eigene Kennung). */
const PROGRESS_CAP = 40

export type Page = 'dashboard' | 'settings' | 'server' | 'updates' | 'problems' | 'diagnose' | 'storage' | 'security' | 'network' | 'mods'
export type ServerTab = 'overview' | 'console' | 'players' | 'files' | 'worlds' | 'backups' | 'schedules' | 'perf' | 'network' | 'mods' | 'settings'

interface State {
  ready: boolean
  settings: Settings
  info: AppInfo | null
  updater: UpdaterState | null
  dismissedVersion: string | null
  servers: Record<string, ServerView>
  logs: Record<string, string[]>
  /** Wie viele Zeilen je Server vorn schon weggefallen sind (feste Zeilennummern für die Konsole). */
  logBase: Record<string, number>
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
  importOpen: boolean
  paletteOpen: boolean
  serverTab: ServerTab
  toast: { id: number; text: string } | null
  /** Große Ansicht (Seitenleiste mit Beschriftung) oder kompakte (nur Symbole). Setzt `useShell`. */
  shell: 'large' | 'compact'
  /** Sieht gerade jemand hin? Verdeckt oder im Tray fragt die Oberfläche nichts ab. */
  visible: boolean
  dismiss: (v: string) => void
  setPage: (p: Page) => void
  openServer: (id: string) => void
  /** Öffnet einen Reiter des gewählten (oder ersten) Servers, wie ihn die Seitenleiste anbietet. */
  navTab: (tab: ServerTab) => void
  setWizard: (open: boolean) => void
  setPack: (open: boolean) => void
  setImport: (open: boolean) => void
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
let toastId = 0
let toastTimer: ReturnType<typeof setTimeout> | undefined
let updateId = 0

const without = <T,>(map: Record<string, T>, id: string): Record<string, T> => {
  if (!(id in map)) return map
  const rest = { ...map }
  delete rest[id]
  return rest
}

/** Konsolenzeilen, die noch nicht im Speicher der Oberfläche stehen, und wer gerade den Puffer lädt. */
const pending = new Map<string, string[]>()
const loading = new Map<string, string[]>()

/** Hängt an den geladenen Puffer nur die Zeilen an, die er noch nicht enthält (`live` kam seit Beginn des Ladens an). */
export function mergeLogs(snapshot: string[], live: string[]): string[] {
  for (let k = Math.min(live.length, snapshot.length); k > 0; k--) {
    if (live.slice(0, k).every((l, i) => l === snapshot[snapshot.length - k + i])) return [...snapshot, ...live.slice(k)].slice(-LOG_CAP)
  }
  return [...snapshot, ...live].slice(-LOG_CAP)
}

export const useStore = create<State>((set, get) => ({
  ready: false,
  bootError: null,
  settings: defaultSettings,
  info: null,
  updater: null,
  dismissedVersion: null,
  servers: {},
  logs: {},
  logBase: {},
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
  importOpen: false,
  paletteOpen: false,
  serverTab: 'overview',
  toast: null,
  shell: 'large',
  visible: true,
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
  openServer: (id) => set({ page: 'server', selected: id, serverTab: 'overview' }),
  navTab: (tab) => {
    const st = get()
    const id = st.selected && st.servers[st.selected] ? st.selected : (Object.values(st.servers).sort((a, b) => a.createdAt.localeCompare(b.createdAt))[0]?.id ?? null)
    // Auch ohne Server öffnet sich die Seite (mit leerem Zustand), statt dass der Klick still ins Leere geht.
    set({ page: 'server', selected: id, serverTab: tab })
  },
  setWizard: (wizardOpen) => set({ wizardOpen }),
  setPack: (packOpen) => set({ packOpen }),
  setImport: (importOpen) => set({ importOpen }),
  setPalette: (paletteOpen) => set({ paletteOpen }),
  setServerTab: (serverTab) => set({ serverTab }),
  notify: (text) => {
    // Jede Meldung hat ihre eigene Uhr: Zweimal derselbe Text hintereinander steht so auch zweimal volle fünf Sekunden.
    const id = ++toastId
    set({ toast: { id, text } })
    clearTimeout(toastTimer)
    toastTimer = setTimeout(() => { if (get().toast?.id === id) set({ toast: null }) }, 5000)
  },
  update: async (patch) => {
    const n = ++updateId
    set((s) => ({ settings: mergeSettings(s.settings, patch) }))
    try {
      const saved = await invoke('settings.update', patch)
      // Kam inzwischen eine neuere Änderung, zählt deren Antwort.
      if (n === updateId) set({ settings: saved })
    } catch (e) {
      // Nicht so tun, als wäre es gespeichert: zurück zum echten Stand und sagen, woran es lag.
      get().notify(`Nicht gespeichert: ${e instanceof Error ? e.message : String(e)}`)
      const real = await invoke('settings.get').catch(() => null)
      if (real && n === updateId) set({ settings: real })
    }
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
        pending.delete(id)
        // Alles zu diesem Server vergessen, sonst sammelt sich mit jedem gelöschten Server Verlauf und Konsole an.
        return {
          servers: without(s.servers, id), logs: without(s.logs, id), logBase: without(s.logBase, id), stats: without(s.stats, id), health: without(s.health, id), problems: without(s.problems, id), problemCounts: without(s.problemCounts, id),
          page: s.selected === id && s.page === 'server' ? 'dashboard' : s.page, selected: s.selected === id ? null : s.selected,
        }
      }),
    )
    // Konsolenzeilen werden gesammelt und alle 100 ms in einem Schritt eingefügt. Das spart bei vielen Zeilen (Serverstart) Rechenzeit.
    let timer: ReturnType<typeof setTimeout> | null = null
    const flush = () => {
      timer = null
      const batch = [...pending]
      pending.clear()
      set((s) => {
        const logs = { ...s.logs }
        const logBase = { ...s.logBase }
        for (const [id, add] of batch) {
          if (!s.servers[id]) continue
          const cur = logs[id] ?? []
          const cut = Math.max(0, cur.length + add.length - LOG_CAP)
          logs[id] = [...cur, ...add].slice(cut)
          if (cut) logBase[id] = (logBase[id] ?? 0) + cut
        }
        return { logs, logBase }
      })
    }
    onEvent('servers.log', ({ id, line }) => {
      const list = pending.get(id) ?? []
      list.push(line)
      pending.set(id, list)
      loading.get(id)?.push(line)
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
        const text = `Server jetzt neu starten? Per SFTP wurde geändert: ${list}.\nDer Server „${cur.name}“ läuft und braucht einen Neustart, damit ${cur.mods ? 'die neue Mod oder das Plugin' : 'die Änderung'} wirkt.`
        void askConfirm(text, { confirm: 'Neu starten' }).then((yes) => {
          if (yes) void invoke('servers.restart', ev.serverId).catch((e: Error) => get().notify(e.message))
          else get().notify(`Hinweis: „${cur.name}“ muss neu gestartet werden, damit die Änderung wirkt.`)
        })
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
    onEvent('servers.progress', (p) => set((s) => {
      const list = Object.entries({ ...without(s.progress, p.token), [p.token]: p })
      return { progress: Object.fromEntries(list.slice(-PROGRESS_CAP)) }
    }))
    const seen = (visible: boolean) => {
      if (get().visible === visible) return
      set({ visible })
      document.documentElement.dataset.idle = visible ? '0' : '1'
      if (visible) void catchUp()
    }
    onEvent('window.visible', seen)
    document.addEventListener('visibilitychange', () => seen(!document.hidden))
  },
}))

/** Verdeckt kamen keine Live-Werte an: Beim Zurückkommen einmal den aktuellen Stand holen. */
async function catchUp() {
  const st = useStore.getState()
  const list = await invoke('servers.list').catch(() => null)
  if (list) useStore.setState({ servers: Object.fromEntries(list.map((v) => [v.id, v])) })
  void st.loadHealth()
  for (const s of list ?? []) if (s.status === 'running') void loadStats(s.id)
  if (st.selected && st.servers[st.selected]) void loadLogs(st.selected)
}

/** Lädt den Log-Puffer eines Servers (beim Öffnen der Konsole). Zeilen, die währenddessen ankommen, gehen weder verloren noch doppelt ein. */
export async function loadLogs(id: string) {
  const live: string[] = [...(pending.get(id) ?? [])]
  loading.set(id, live)
  try {
    const lines = await invoke('servers.logs', id)
    if (loading.get(id) !== live) return
    pending.delete(id)
    useStore.setState((s) => (s.servers[id] ? { logs: { ...s.logs, [id]: mergeLogs(lines, live) }, logBase: { ...s.logBase, [id]: (s.logBase[id] ?? 0) + (s.logs[id]?.length ?? 0) } } : s))
  } catch (e) {
    console.error('Konsole laden:', e)
  } finally {
    if (loading.get(id) === live) loading.delete(id)
  }
}

export async function loadStats(id: string) {
  const h = await invoke('stats.history', id).catch(() => null)
  if (h) useStore.setState((s) => (s.servers[id] ? { stats: { ...s.stats, [id]: h.slice(-360) } } : s))
}
