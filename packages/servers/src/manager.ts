import { extractTrusted } from './unzip'
import { randomBytes } from 'node:crypto'
import { appendFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs'
import os from 'node:os'
import { isAbsolute, join, resolve, sep } from 'node:path'
import {
  CreateServerInputSchema, ImportServerInputSchema, LOADER_INFO, SERVER_ID, ServerRecordSchema,
  type AppEvents, type BackupInfo, type PlayerAction, type PlayerEntry, type PlayerProfile, type StatsSample, type WorldInfo, type CreateServerInput, type CrashReport, type ServerRecord, type ImportServerInput, type SoftwareStatus, type ServerStatus, type ServerView, type SystemMemory, type VersionInfo, type Loader,
} from '@trm/core'
import { analyzeCrash } from './crash'
import { downloadFile, type FetchLike } from './download'
import { ensureJava, listJavaRuntimes, removeJavaRuntimes } from './java'
import { jvmArgs } from './jvm'
import { findFreePort, isPortFree, isUdpPortFree } from './ports'
import { runInstaller, type InstallerRunner } from './installer'
import { installCrossplay, LOADER_DEFS } from './loaders'
import { BackupService, type SaveHost } from './backups'
import { ServerFiles } from './files'
import { PlayerTracker, playerCommand } from './players'
import { cpuPercent, defaultStatReader, LowTpsDetector, parseTps, StatsStore, type ProcStat, type StatReader } from './stats'
import { geyserConfig } from './providers/geyser'
import { exportWorld, importWorldZip, listWorlds, resetWorld, WORLD_NAME } from './worlds'
import { parseProperties, updateProperties } from './properties'
import { SleepServer } from './smartstart'
import { readPositions, type PlayerPos } from './positions'
import { parseListOutput, ServerProcess, type LaunchSpec } from './process'
import { rconCommand, rconPassword } from './rcon'
import { serverListPing } from './ping'
import { ProblemService, readCrashFiles } from './assistant/service'

export type EmitFn = <K extends 'servers.status' | 'servers.removed' | 'servers.log' | 'servers.progress' | 'servers.stats' | 'problems.changed' | 'problems.new'>(event: K, payload: AppEvents[K]) => void

export interface ManagerDeps {
  dataDir: string
  /** Ordner für Java-Laufzeiten. Standard: <dataDir>/runtimes. Unter Windows %LOCALAPPDATA%\TRM-Craft\runtimes (kein Roaming, keine Admin-Rechte). */
  runtimesDir?: string
  emit: EmitFn
  fetchImpl?: FetchLike
  platform?: NodeJS.Platform
  /** Nur für Tests: ersetzt den Java-Start. */
  launcher?: (r: ServerRecord, javaPath: string, dir: string) => LaunchSpec
  ensureJavaImpl?: typeof ensureJava
  downloadImpl?: typeof downloadFile
  installerRunner?: InstallerRunner
  /** Nur für Tests: ersetzt die Loader-Installation. */
  loaderDefs?: typeof LOADER_DEFS
  portCheck?: (p: number, udp?: boolean) => Promise<boolean>
  restartDelayMs?: (attempt: number) => number
  statReader?: StatReader
  /** Wird bei anhaltend niedrigen TPS aufgerufen. */
  onLowTps?: (id: string, tps: number) => void
}

interface Runtime {
  proc: ServerProcess
  logs: string[]
  restarts: number
  restartWindowStart: number
  lastCrash?: CrashReport
  restartTimer?: NodeJS.Timeout
  known: Set<string>
  lastTps?: number
  tpsPending?: NodeJS.Timeout
  /** Lokaler RCON-Zugang (nur 127.0.0.1, Passwort gilt nur für diesen Start). */
  rcon?: { port: number; password: string }
  /** Bedrock: Antwort auf `list` wird gerade erwartet. */
  listWait?: { until: number; header?: number }
  rconFails: number
  /** Smart-Start: Listener, solange der Server schläft; Zeitpunkt, seit dem niemand mehr online ist. */
  sleeper?: SleepServer
  emptySince?: number
  /** Neue Logzeilen, die der Fehler-Assistent noch prüfen muss, und die letzten davor (für Zusammenhänge). */
  scanQueue: string[]
  scanCtx: string[]
  scanTimer?: NodeJS.Timeout
}

const LOG_LIMIT = 2000
const RESTART_WINDOW_MS = 10 * 60_000
const MAX_RESTARTS = 5

/** Erkennt, wie ein vorhandener Server gestartet wird: Argument-Datei (Forge/NeoForge) oder eine JAR. */
export function detectLaunch(dir: string): ServerRecord['launch'] | null {
  for (const group of [['net', 'minecraftforge', 'forge'], ['net', 'neoforged', 'neoforge']]) {
    const base = join(dir, 'libraries', ...group)
    if (existsSync(base)) for (const v of readdirSync(base)) if (existsSync(join(base, v, 'win_args.txt')) || existsSync(join(base, v, 'unix_args.txt'))) return { type: 'args', argsFile: `libraries/${group.join('/')}/${v}/{platform}_args.txt` }
  }
  if (existsSync(join(dir, 'server.jar'))) return { type: 'jar', jar: 'server.jar' }
  const jars = readdirSync(dir).filter((f) => f.endsWith('.jar') && !/installer/i.test(f))
  return jars.length === 1 ? { type: 'jar', jar: jars[0]! } : null
}

const slug = (s: string) => s.toLowerCase().normalize('NFKD').replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 28) || 'server'

export class ServerManager {
  private records: ServerRecord[] = []
  private runtimes = new Map<string, Runtime>()
  private resumeIds: string[] = []
  private readonly serversDir: string
  private readonly runtimesDir: string
  private readonly file: string
  private shuttingDown = false
  private trackers = new Map<string, PlayerTracker>()
  private readonly stats = new StatsStore()
  private readonly lowTps = new LowTpsDetector()
  private prevStat = new Map<string, { t: number; s: ProcStat }>()
  /** Error-Assistent: erkennt Fehler in Logs und merkt sich sie je Server. */
  readonly problems: ProblemService
  private monitor: NodeJS.Timeout | null = null
  private reconciler: NodeJS.Timeout | null = null
  private monitorTicks = 0
  private readonly backups = new BackupService()

  constructor(private readonly d: ManagerDeps) {
    this.serversDir = join(d.dataDir, 'servers')
    this.runtimesDir = d.runtimesDir ?? join(d.dataDir, 'runtimes')
    this.file = join(d.dataDir, 'servers.json')
    mkdirSync(this.serversDir, { recursive: true })
    this.problems = new ProblemService({
      fileFor: (scope) => (scope === '_app' ? join(d.dataDir, 'problems-app.json') : join(this.serverDir(scope), '.trm', 'problems.json')),
      dbFile: join(d.dataDir, 'errors-db.json'),
      emitChanged: (scope) => this.d.emit('problems.changed', { scope }),
      emitNew: (p) => this.d.emit('problems.new', p),
    })
    this.load()
  }

  // ---------- Persistenz ----------
  private load() {
    try {
      const raw = JSON.parse(readFileSync(this.file, 'utf8')) as { servers?: unknown[]; resume?: string[] }
      this.records = (raw.servers ?? []).flatMap((s) => {
        const r = ServerRecordSchema.safeParse(s)
        return r.success ? [r.data] : []
      })
      this.resumeIds = raw.resume ?? []
    } catch {
      this.records = []
    }
  }

  private save() {
    const tmp = `${this.file}.tmp`
    writeFileSync(tmp, JSON.stringify({ servers: this.records, resume: this.resumeIds }, null, 2))
    renameSync(tmp, this.file)
  }

  // ---------- Helfer ----------
  /** Verhindert Path-Traversal: IDs müssen dem Muster entsprechen und im Server-Ordner liegen. */
  serverDir(id: string): string {
    if (!SERVER_ID.test(id)) throw new Error('Ungültige Server-ID.')
    const dir = resolve(this.serversDir, id)
    if (!dir.startsWith(resolve(this.serversDir) + sep)) throw new Error('Ungültiger Pfad.')
    return dir
  }

  recordOf(id: string): ServerRecord {
    return this.rec(id)
  }

  statusOf(id: string): ServerStatus {
    return this.runtimes.get(id)?.proc.status ?? 'stopped'
  }

  private rec(id: string): ServerRecord {
    const r = this.records.find((x) => x.id === id)
    if (!r) throw new Error('Server nicht gefunden.')
    return r
  }

  private rt(id: string): Runtime {
    let r = this.runtimes.get(id)
    if (!r) {
      r = { proc: new ServerProcess(), logs: [], restarts: 0, restartWindowStart: Date.now(), known: new Set(), rconFails: 0, scanQueue: [], scanCtx: [] }
      this.runtimes.set(id, r)
      this.wire(id, r)
    }
    return r
  }

  view(id: string): ServerView {
    const r = this.rec(id)
    const rt = this.runtimes.get(id)
    return {
      ...r,
      status: rt?.proc.status ?? 'stopped',
      players: [...(rt?.proc.players ?? [])],
      startedAt: rt?.proc.startedAt ?? null,
      restarts: rt?.restarts ?? 0,
      lastCrash: rt?.lastCrash,
      sleeping: !!rt?.sleeper?.listening,
    }
  }

  list(): ServerView[] {
    return this.records.map((r) => this.view(r.id))
  }

  private push(id: string) {
    this.d.emit('servers.status', this.view(id))
  }

  memory(): SystemMemory {
    return { totalMb: Math.round(os.totalmem() / 1048576), freeMb: Math.round(os.freemem() / 1048576) }
  }

  /** Protokoll der Java-Installation (logs/java.log), damit sich Fehler nachvollziehen lassen. */
  private javaLog(msg: string) {
    try {
      const dir = join(this.d.dataDir, 'logs')
      mkdirSync(dir, { recursive: true })
      appendFileSync(join(dir, 'java.log'), `${new Date().toISOString()} ${msg}\n`)
    } catch { /* Logging darf nie stören */ }
  }

  /** Installierte Java-Laufzeiten dieser App. */
  javaInstalled(): { major: number; path: string }[] {
    return listJavaRuntimes(this.runtimesDir)
  }

  /** Installiert die Java-Version, die ein Server braucht (oder `major`), und stellt den Server darauf ein. Gibt die Version zurück. */
  async fixJava(id: string, major?: number): Promise<number> {
    const r = this.rec(id)
    const need = major ?? (await (this.d.loaderDefs ?? LOADER_DEFS)[r.loader].javaMajor(r.mcVersion, this.d.fetchImpl))
    await (this.d.ensureJavaImpl ?? ensureJava)({ runtimesDir: this.runtimesDir, major: need, platform: this.d.platform, fetchImpl: this.d.fetchImpl, log: (m) => this.javaLog(m), onProgress: (label, percent) => this.d.emit('servers.progress', { token: `fix-${id}`, label, percent }) })
    if (r.javaMajor !== need) { r.javaMajor = need; this.save(); this.push(id) }
    return need
  }

  /** Löscht die Laufzeiten, damit sie beim nächsten Start frisch geladen werden. Nur bei gestoppten Servern. */
  javaRepair(): number {
    if (this.activeCount() > 0) throw new Error('Stoppe zuerst alle Server, bevor du Java reparierst.')
    return removeJavaRuntimes(this.runtimesDir)
  }

  async versions(loader: Loader): Promise<VersionInfo[]> {
    return (this.d.loaderDefs ?? LOADER_DEFS)[loader].versions(this.d.fetchImpl)
  }

  private usedPorts(except?: string): Set<number> {
    return new Set(this.records.filter((r) => r.id !== except).flatMap((r) => (r.bedrockPort ? [r.port, r.bedrockPort] : [r.port])))
  }

  private async portFree(p: number, udp = false) {
    if (this.d.portCheck) return this.d.portCheck(p, udp)
    return udp ? isUdpPortFree(p) : isPortFree(p)
  }

  // ---------- Erstellen ----------
  async create(token: string, raw: CreateServerInput): Promise<ServerRecord> {
    const input = CreateServerInputSchema.parse(raw) // erzwingt acceptEula === true
    const progress = (label: string, percent: number | null) => this.d.emit('servers.progress', { token, label, percent })

    const info = LOADER_INFO[input.loader]
    const defs = this.d.loaderDefs ?? LOADER_DEFS
    const owner = input.port ? this.records.find((r) => r.port === input.port) : undefined
    if (owner) throw new Error(`Port ${input.port} ist bereits dem Server „${owner.name}“ zugewiesen.`)
    const udp = !!info.udp
    const port = input.port ?? (await findFreePort(info.defaultPort ?? 25565, this.usedPorts(), (p) => this.portFree(p, udp)))
    if (!(await this.portFree(port, udp))) throw new Error(`Port ${port} ist auf diesem PC bereits belegt.`)
    // Proxys lesen ihren Port aus einer Konfigurationsdatei, die erst beim ersten Start entsteht.
    if (info.proxy && port !== info.defaultPort) {
      const other = this.records.find((r) => r.port === info.defaultPort)
      throw new Error(other
        ? `${info.label} läuft zunächst auf Port ${info.defaultPort}, und den nutzt schon „${other.name}“. Ändere zuerst dessen Port in den Server-Einstellungen, dann kannst du diesen Proxy erstellen.`
        : `${info.label} läuft zunächst auf Port ${info.defaultPort}. Dieser Port ist auf diesem PC belegt. Beende das andere Programm oder ändere den Port später in der Konfigurationsdatei.`)
    }

    const id = `${slug(input.name)}-${randomBytes(2).toString('hex')}`
    const dir = this.serverDir(id)
    mkdirSync(dir, { recursive: true })
    try {
      progress('Version wird gesucht …', null)
      const javaMajor = await defs[input.loader].javaMajor(input.mcVersion, this.d.fetchImpl)
      const java = info.java
        ? await (this.d.ensureJavaImpl ?? ensureJava)({ runtimesDir: this.runtimesDir, major: javaMajor, platform: this.d.platform, fetchImpl: this.d.fetchImpl, onProgress: progress, log: (m) => this.javaLog(m) })
        : ''
      const result = await defs[input.loader].install({
        dir, version: input.mcVersion, loaderVersion: input.loaderVersion, java, platform: this.d.platform ?? process.platform, fetchImpl: this.d.fetchImpl,
        download: this.d.downloadImpl ?? downloadFile, run: this.d.installerRunner ?? runInstaller, extract: (zip, to) => extractTrusted(zip, to, this.d.platform), progress,
      })
      if (info.extFolder) mkdirSync(join(dir, info.extFolder), { recursive: true })

      const acceptedAt = info.proxy ? null : new Date().toISOString()
      let bedrockPort: number | undefined
      if (info.edition === 'bedrock') {
        const f = join(dir, 'server.properties')
        const props: Record<string, string> = { 'server-port': String(port), 'server-portv6': String(port + 1) }
        if (input.motd) props['server-name'] = input.motd.replace(/[\r\n;]/g, ' ')
        if (input.seed) props['level-seed'] = input.seed.replace(/[\r\n]/g, '')
        if (input.gamemode) props.gamemode = input.gamemode
        if (input.difficulty) props.difficulty = input.difficulty === 'peaceful' ? 'peaceful' : input.difficulty
        if (input.maxPlayers) props['max-players'] = String(input.maxPlayers)
        writeFileSync(f, updateProperties(existsSync(f) ? readFileSync(f, 'utf8') : '', props))
      } else if (!info.proxy) {
        writeFileSync(join(dir, 'eula.txt'), `# Vom Nutzer in TRM-Craft akzeptiert am ${acceptedAt}\n# https://aka.ms/MinecraftEULA\neula=true\n`)
        const props: Record<string, string> = { 'server-port': String(port) }
        if (input.motd) props.motd = input.motd.replace(/[\r\n]/g, ' ')
        if (input.seed) props['level-seed'] = input.seed.replace(/[\r\n]/g, '')
        if (input.gamemode) props.gamemode = input.gamemode
        if (input.difficulty) props.difficulty = input.difficulty
        if (input.maxPlayers) props['max-players'] = String(input.maxPlayers)
        writeFileSync(join(dir, 'server.properties'), updateProperties('', props))
        if (input.worldZip) {
          progress('Welt wird importiert …', null)
          await importWorldZip(input.worldZip, dir, 'world', true)
        }
        if (input.crossplay && info.crossplay) {
          bedrockPort = await findFreePort(19132, new Set([...this.usedPorts(), port]), (p) => this.portFree(p, true))
          await installCrossplay({ dir, fetchImpl: this.d.fetchImpl, download: this.d.downloadImpl ?? downloadFile, progress }, port, bedrockPort)
        }
      }

      const record = ServerRecordSchema.parse({
        id, name: input.name, loader: input.loader, mcVersion: input.mcVersion, build: result.build, port, ramMb: input.ramMb,
        jvmPreset: 'aikar', javaMajor: info.java ? javaMajor : undefined, launch: result.launch, crossplay: !!bedrockPort, bedrockPort, edition: info.edition, autoRestart: true, smartStart: { enabled: false, idleMinutes: 15 }, autostart: false, eulaAcceptedAt: acceptedAt, createdAt: new Date().toISOString(),
      })
      this.records.push(record)
      this.save()
      progress('Fertig', 100)
      this.push(id)
      return record
    } catch (e) {
      rmSync(dir, { recursive: true, force: true })
      throw e
    }
  }

  // ---------- Steuerung ----------
  private wire(id: string, rt: Runtime) {
    const p = rt.proc
    p.on('status', () => this.push(id))
    p.on('players', (list) => {
      const tr = this.tracker(id)
      const now = new Set(list)
      for (const n of now) if (!rt.known.has(n)) tr.join(n)
      for (const n of rt.known) if (!now.has(n)) tr.leave(n)
      rt.known = now
      this.push(id)
    })
    p.on('line', (line) => {
      // Die Abfragen von TRM-Craft (RCON-Verbindungen, `list` bei Bedrock) sollen die Konsole nicht zumüllen.
      if (/RCON (Client|Listener)|Rcon connection from|Thread RCON/i.test(line)) return
      if (rt.listWait && Date.now() < rt.listWait.until) {
        const l = parseListOutput(line)
        if (l) { if (l.names.length === 0 && l.online > 0) rt.listWait.header = l.online; else { rt.listWait = undefined; if (p.status === 'running') p.setPlayers(l.names) }; return }
        if (rt.listWait.header !== undefined) { const names = line.replace(/^\[[^\]]*\]\s*/, '').split(/,\s*/).map((x) => x.trim()).filter(Boolean); rt.listWait = undefined; if (p.status === 'running') p.setPlayers(names); return }
      }
      if (rt.tpsPending) {
        const v = parseTps(line)
        if (v !== null) {
          rt.lastTps = v
          clearTimeout(rt.tpsPending)
          rt.tpsPending = undefined
          return // die TPS-Abfrage soll die Konsole nicht zumüllen
        }
      }
      rt.logs.push(line)
      if (rt.logs.length > LOG_LIMIT) rt.logs.splice(0, rt.logs.length - LOG_LIMIT)
      this.d.emit('servers.log', { id, line })
      this.scheduleScan(id, rt, line)
    })
    p.on('exit', ({ code, crashed }) => {
      if (!crashed) { if (!this.shuttingDown) void this.armSleep(id); return }
      const note = `[TRM-Craft] Der Server wurde beendet (Code ${code ?? '?'}).`
      rt.logs.push(note); this.d.emit('servers.log', { id, line: note })
      // Nach einem Absturz auch den Crash-Report und hs_err-Dateien lesen.
      try { this.problems.feed(id, [...rt.logs.slice(-400), ...readCrashFiles(this.serverDir(id), rt.proc.startedAt ?? Date.now() - 600_000)]) } catch { /* ignorieren */ }
      rt.lastCrash = analyzeCrash(rt.logs, code)
      this.push(id)
      void this.maybeRestart(id, rt)
    })
  }

  /** Sammelt neue Zeilen und prüft sie gebündelt (höchstens einmal pro Sekunde). */
  private scheduleScan(id: string, rt: Runtime, line: string) {
    rt.scanQueue.push(line)
    if (rt.scanQueue.length > 2000) rt.scanQueue.splice(0, rt.scanQueue.length - 2000)
    if (rt.scanTimer) return
    rt.scanTimer = setTimeout(() => {
      rt.scanTimer = undefined
      const batch = rt.scanQueue.splice(0)
      try { this.problems.feed(id, [...rt.scanCtx, ...batch], rt.scanCtx.length) } catch { /* Erkennung darf den Server nie stören */ }
      rt.scanCtx = [...rt.scanCtx, ...batch].slice(-20)
    }, 1000)
  }

  /** Meldungen der App (Tunnel, SFTP …) an den Fehler-Assistenten. Ohne Server-ID gelten sie für die ganze App. */
  feedProblems(scope: string, lines: string[]): void { this.problems.feed(scope, lines) }

  private async maybeRestart(id: string, rt: Runtime) {
    const r = this.records.find((x) => x.id === id)
    if (!r || !r.autoRestart || this.shuttingDown) return
    // Konfigurationsfehler lösen sich durch Neustarts nicht.
    if (['port-in-use', 'eula', 'corrupt-jar', 'java-too-old'].includes(rt.lastCrash?.kind ?? '')) return
    const now = Date.now()
    if (now - rt.restartWindowStart > RESTART_WINDOW_MS) (rt.restarts = 0, (rt.restartWindowStart = now))
    if (rt.restarts >= MAX_RESTARTS) {
      this.d.emit('servers.log', { id, line: '[TRM-Craft] Zu viele Abstürze, automatischer Neustart wird deaktiviert.' })
      return
    }
    const delay = (this.d.restartDelayMs ?? ((n) => Math.min(5000 * 2 ** n, 60_000)))(rt.restarts)
    rt.restarts++
    this.d.emit('servers.log', { id, line: `[TRM-Craft] Server abgestürzt, Neustart in ${Math.round(delay / 1000)} s (Versuch ${rt.restarts}/${MAX_RESTARTS}).` })
    rt.restartTimer = setTimeout(() => void this.start(id).catch(() => {}), delay)
  }

  async start(id: string): Promise<void> {
    const r = this.rec(id)
    const rt = this.rt(id)
    if (rt.proc.status === 'starting' || rt.proc.status === 'running' || rt.proc.status === 'stopping') return
    clearTimeout(rt.restartTimer)
    const proxy = LOADER_INFO[r.loader].proxy
    if (!proxy && !r.eulaAcceptedAt) throw new Error('Die Minecraft-EULA wurde nicht akzeptiert.')
    const dir = this.serverDir(id)
    if (r.launch.type === 'jar' && !existsSync(join(dir, r.launch.jar))) throw new Error(`${r.launch.jar} fehlt. Erstelle den Server neu.`)
    for (const other of this.records) {
      if (other.id !== id && other.port === r.port && this.runtimes.get(other.id)?.proc.status === 'running') throw new Error(`Port ${r.port} wird bereits von „${other.name}“ genutzt.`)
    }
    await this.disarmSleep(id)
    const udp = !!LOADER_INFO[r.loader].udp
    if (!(await this.portFree(r.port, udp))) throw new Error(`Port ${r.port} ist belegt. Ändere den Port in den Server-Einstellungen.`)
    if (r.bedrockPort && !(await this.portFree(r.bedrockPort, true))) throw new Error(`Der Bedrock-Port ${r.bedrockPort} (UDP) ist belegt.`)
    const java = r.javaMajor
      ? await (this.d.ensureJavaImpl ?? ensureJava)({
          runtimesDir: this.runtimesDir, major: r.javaMajor, platform: this.d.platform, fetchImpl: this.d.fetchImpl, log: (m) => this.javaLog(m),
          onProgress: (label, percent) => this.d.emit('servers.progress', { token: `start-${id}`, label, percent }),
        })
      : ''
    rt.lastCrash = undefined
    rt.logs.length = 0
    // Java: RCON nur lokal einschalten (zufälliges Passwort bei jedem Start). Darüber fragt TRM-Craft die echten Spieler ab.
    rt.rcon = undefined; rt.rconFails = 0
    if (!proxy && LOADER_INFO[r.loader].edition === 'java' && r.launch.type === 'jar') {
      try {
        const file = join(dir, 'server.properties')
        const rport = await findFreePort(25575, new Set([...this.usedPorts(), r.port]), (p) => this.portFree(p, false))
        const pw = rconPassword()
        writeFileSync(file, updateProperties(existsSync(file) ? readFileSync(file, 'utf8') : '', { 'enable-rcon': 'true', 'rcon.port': String(rport), 'rcon.password': pw, 'broadcast-rcon-to-ops': 'false' }))
        rt.rcon = { port: rport, password: pw }
      } catch { /* ohne RCON: Abgleich über Ping und Log */ }
    }
    const spec = this.d.launcher?.(r, java, dir) ?? (r.launch.type === 'exe' ? { command: join(dir, r.launch.exe), args: [], cwd: dir } : { command: java, args: jvmArgs(r, this.d.platform), cwd: dir })
    rt.proc.start(spec)
    this.applyPriority(rt.proc.pid, r.limits.priority)
  }

  async stop(id: string): Promise<void> {
    const rt = this.runtimes.get(id)
    if (!rt) return
    clearTimeout(rt.restartTimer)
    await rt.proc.stop()
  }

  async restart(id: string): Promise<void> {
    await this.stop(id)
    await this.start(id)
  }

  async kill(id: string): Promise<void> {
    const rt = this.runtimes.get(id)
    if (!rt) return
    clearTimeout(rt.restartTimer)
    await rt.proc.kill()
  }

  command(id: string, command: string): void {
    this.rt(id).proc.send(command)
  }

  logs(id: string): string[] {
    this.rec(id)
    return [...(this.runtimes.get(id)?.logs ?? [])]
  }

  update(id: string, patch: Partial<Pick<ServerRecord, 'name' | 'ramMb' | 'jvmPreset' | 'autoRestart' | 'autostart' | 'smartStart' | 'port' | 'backup' | 'notify' | 'limits'>>): ServerRecord {
    const r = this.rec(id)
    if (patch.port !== undefined && patch.port !== r.port) {
      const clash = this.records.find((x) => x.id !== id && x.port === patch.port)
      if (clash) throw new Error(`Port ${patch.port} gehört bereits zu „${clash.name}“.`)
    }
    if (patch.port !== undefined && patch.port !== r.port && LOADER_INFO[r.loader].proxy) throw new Error('Der Port eines Proxys wird in dessen Konfigurationsdatei geändert.')
    const next = ServerRecordSchema.parse({ ...r, ...patch })
    this.records[this.records.indexOf(r)] = next
    if (patch.port !== undefined && patch.port !== r.port) this.setProperties(id, { 'server-port': String(patch.port) })
    this.save()
    this.push(id)
    if (patch.smartStart !== undefined || patch.port !== undefined) void this.armSleep(id)
    return next
  }

  async remove(id: string): Promise<void> {
    const r = this.rec(id)
    const st = this.runtimes.get(id)?.proc.status
    if (st && st !== 'stopped' && st !== 'crashed') throw new Error('Stoppe den Server, bevor du ihn löschst.')
    await this.disarmSleep(id)
    const dir = this.serverDir(id)
    this.runtimes.delete(id)
    this.trackers.delete(id)
    this.stats.clear(id)
    this.records = this.records.filter((x) => x !== r)
    this.save()
    rmSync(dir, { recursive: true, force: true })
    this.d.emit('servers.removed', id)
  }

  getProperties(id: string): Record<string, string> {
    this.rec(id)
    const f = join(this.serverDir(id), 'server.properties')
    const all = existsSync(f) ? parseProperties(readFileSync(f, 'utf8')) : {}
    // Der lokale RCON-Zugang gehört TRM-Craft: Passwort und Port erscheinen weder in der Oberfläche noch in der Fernsteuerung.
    for (const k of ['enable-rcon', 'rcon.port', 'rcon.password', 'broadcast-rcon-to-ops']) delete all[k]
    return all
  }

  setProperties(id: string, values: Record<string, string>): void {
    this.rec(id)
    for (const k of Object.keys(values)) if (/^(enable-rcon|rcon\..*|broadcast-rcon-to-ops)$/.test(k)) delete values[k]
    const f = join(this.serverDir(id), 'server.properties')
    writeFileSync(f, updateProperties(existsSync(f) ? readFileSync(f, 'utf8') : '', values))
  }

  /** Setzt die Prozess-Priorität (Ressourcenlimit). "high" bedeutet nur leicht erhöht, damit der PC bedienbar bleibt. */
  private applyPriority(pid: number | undefined, p: 'low' | 'normal' | 'high') {
    if (!pid || p === 'normal') return
    try { os.setPriority(pid, p === 'low' ? os.constants.priority.PRIORITY_BELOW_NORMAL : os.constants.priority.PRIORITY_ABOVE_NORMAL) } catch { /* nicht kritisch */ }
  }

  // ---------- Server-Software aktualisieren ----------
  async softwareStatus(id: string): Promise<SoftwareStatus> {
    const r = this.rec(id)
    const def = (this.d.loaderDefs ?? LOADER_DEFS)[r.loader]
    if (!def.latest || r.launch.type !== 'jar' || r.launch.jar !== 'server.jar') return { supported: false, available: false, current: r.build, reason: 'Diese Server-Software wird nicht automatisch aktualisiert. Erstelle den Server für eine neue Version neu.' }
    const latest = await def.latest(r.mcVersion, this.d.fetchImpl)
    return { supported: true, current: r.build, latest, available: !!latest && latest !== r.build }
  }

  /** Lädt den neuesten Build, sichert vorher und ersetzt server.jar. Der Server muss gestoppt sein. */
  async updateSoftware(id: string): Promise<void> {
    this.requireStopped(id)
    const st = await this.softwareStatus(id)
    if (!st.supported) throw new Error(st.reason ?? 'Nicht unterstützt.')
    if (!st.available) throw new Error('Die Server-Software ist bereits aktuell.')
    const r = this.rec(id)
    const def = (this.d.loaderDefs ?? LOADER_DEFS)[r.loader]
    const dir = this.serverDir(id)
    await this.backupCreate(id, 'vor-update')
    const tmp = mkdtempSync(join(dir, '.trm-sw-'))
    try {
      const res = await def.install({ dir: tmp, version: r.mcVersion, java: '', platform: this.d.platform ?? process.platform, fetchImpl: this.d.fetchImpl, download: this.d.downloadImpl ?? downloadFile, run: this.d.installerRunner ?? runInstaller, extract: (zip, to) => extractTrusted(zip, to, this.d.platform), progress: (label, percent) => this.d.emit('servers.progress', { token: `update-${id}`, label, percent }) })
      if (res.launch.type !== 'jar') throw new Error('Unerwartetes Ergebnis.')
      mkdirSync(join(dir, '.trm'), { recursive: true })
      if (existsSync(join(dir, 'server.jar'))) renameSync(join(dir, 'server.jar'), join(dir, '.trm', 'server.jar.alt'))
      renameSync(join(tmp, res.launch.jar), join(dir, 'server.jar'))
      this.records[this.records.indexOf(r)] = { ...r, build: res.build ?? st.latest }
      this.save()
      this.push(id)
    } finally {
      rmSync(tmp, { recursive: true, force: true })
    }
  }

  // ---------- Klonen ----------
  async clone(id: string, name: string): Promise<ServerRecord> {
    this.requireStopped(id)
    const r = this.rec(id)
    const nm = ServerRecordSchema.shape.name.parse(name)
    const info = LOADER_INFO[r.loader]
    const nid = `${slug(nm)}-${randomBytes(2).toString('hex')}`
    const dest = this.serverDir(nid)
    const taken = this.usedPorts()
    const port = await findFreePort(info.defaultPort ?? (info.udp ? 19132 : 25565), taken, (p) => this.portFree(p, !!info.udp))
    taken.add(port)
    const bedrockPort = r.bedrockPort ? await findFreePort(19132, taken, (p) => this.portFree(p, true)) : undefined
    const skip = new Set(['logs', 'crash-reports', 'players.json', 'restore-tmp'])
    cpSync(this.serverDir(id), dest, { recursive: true, filter: (src) => !skip.has(src.split(/[\\/]/).pop() ?? '') })
    const next = ServerRecordSchema.parse({ ...r, id: nid, name: nm, port, bedrockPort, autostart: false, createdAt: new Date().toISOString() })
    this.records.push(next)
    this.save()
    if (!info.proxy) this.setProperties(nid, { 'server-port': String(port) })
    const geyser = join(dest, 'plugins', 'Geyser-Spigot', 'config.yml')
    if (bedrockPort && existsSync(geyser) && readFileSync(geyser, 'utf8').includes('Von TRM-Craft erzeugt')) writeFileSync(geyser, geyserConfig(bedrockPort, port))
    this.push(nid)
    return next
  }

  // ---------- Import eines vorhandenen Ordners ----------
  async importFolder(raw: ImportServerInput): Promise<ServerRecord> {
    const input = ImportServerInputSchema.parse(raw)
    if (!isAbsolute(input.path) || !existsSync(input.path) || !statSync(input.path).isDirectory()) throw new Error('Der Ordner existiert nicht.')
    const src = resolve(input.path)
    if (src === resolve(this.d.dataDir) || src.startsWith(resolve(this.serversDir) + sep) || resolve(this.serversDir).startsWith(src + sep) || src === resolve(src, '..')) throw new Error('Dieser Ordner kann nicht importiert werden.')
    const info = LOADER_INFO[input.loader]
    const defs = this.d.loaderDefs ?? LOADER_DEFS
    const launch = detectLaunch(src)
    if (!launch) throw new Error('Im Ordner wurde keine Server-JAR gefunden (erwartet: server.jar oder genau eine .jar-Datei).')
    const id = `${slug(input.name)}-${randomBytes(2).toString('hex')}`
    const dir = this.serverDir(id)
    const propsFile = join(src, 'server.properties')
    const wanted = existsSync(propsFile) ? Number(parseProperties(readFileSync(propsFile, 'utf8'))['server-port']) : NaN
    const taken = this.usedPorts()
    const start = Number.isInteger(wanted) && wanted >= 1024 ? wanted : (info.defaultPort ?? 25565)
    const port = await findFreePort(start, taken, (p) => this.portFree(p, !!info.udp))
    try {
      cpSync(src, dir, { recursive: true })
      const javaMajor = info.java ? await defs[input.loader].javaMajor(input.mcVersion, this.d.fetchImpl) : undefined
      if (!info.proxy) {
        writeFileSync(join(dir, 'eula.txt'), `# Vom Nutzer in TRM-Craft akzeptiert am ${new Date().toISOString()}\n# https://aka.ms/MinecraftEULA\neula=true\n`)
        if (existsSync(join(dir, 'server.properties')) || port !== wanted) this.setPropsAt(dir, { 'server-port': String(port) })
      }
      const record = ServerRecordSchema.parse({
        id, name: input.name, loader: input.loader, mcVersion: input.mcVersion, port, ramMb: input.ramMb, jvmPreset: 'aikar', javaMajor, launch,
        edition: info.edition, autoRestart: true, smartStart: { enabled: false, idleMinutes: 15 }, autostart: false, eulaAcceptedAt: info.proxy ? null : new Date().toISOString(), createdAt: new Date().toISOString(),
      })
      this.records.push(record)
      this.save()
      this.push(id)
      return record
    } catch (e) {
      rmSync(dir, { recursive: true, force: true })
      throw e
    }
  }

  private setPropsAt(dir: string, values: Record<string, string>) {
    const f = join(dir, 'server.properties')
    writeFileSync(f, updateProperties(existsSync(f) ? readFileSync(f, 'utf8') : '', values))
  }

  // ---------- Icon ----------
  /** Speichert ein 64x64-PNG als server-icon.png. Die UI skaliert vorher; hier wird Format und Größe geprüft. */
  setIcon(id: string, pngBase64: string): void {
    const r = this.rec(id)
    if (LOADER_INFO[r.loader].proxy || r.edition === 'bedrock') throw new Error('Dieser Server-Typ unterstützt kein Icon.')
    const buf = Buffer.from(pngBase64, 'base64')
    if (buf.length > 100_000 || buf.length < 24 || buf.subarray(0, 8).toString('hex') !== '89504e470d0a1a0a') throw new Error('Das Icon muss ein PNG sein.')
    if (buf.readUInt32BE(16) !== 64 || buf.readUInt32BE(20) !== 64) throw new Error('Das Icon muss 64 x 64 Pixel groß sein.')
    writeFileSync(join(this.serverDir(id), 'server-icon.png'), buf)
  }

  getIcon(id: string): string | null {
    this.rec(id)
    const f = join(this.serverDir(id), 'server-icon.png')
    return existsSync(f) ? `data:image/png;base64,${readFileSync(f).toString('base64')}` : null
  }

  // ---------- Spieler ----------
  private tracker(id: string): PlayerTracker {
    let t = this.trackers.get(id)
    if (!t) { t = new PlayerTracker(join(this.serverDir(id), '.trm', 'players.json')); this.trackers.set(id, t) }
    return t
  }

  playersList(id: string): PlayerEntry[] {
    this.rec(id)
    return this.tracker(id).list()
  }

  /** Profil eines Spielers: Statistik aus dem Verlauf plus OP/Bann/Whitelist aus den Server-Dateien. */
  playerProfile(id: string, name: string): PlayerProfile | null {
    this.rec(id)
    const base = this.tracker(id).profile(name)
    if (!base) return null
    const dir = this.serverDir(id)
    const has = (file: string) => {
      try { const j = JSON.parse(readFileSync(join(dir, file), 'utf8')) as { name?: string }[]; return j.some((e) => e.name?.toLowerCase() === name.toLowerCase()) } catch { return false }
    }
    return { ...base, flags: { op: has('ops.json'), banned: has('banned-players.json'), whitelisted: has('whitelist.json') } }
  }

  playerAction(id: string, action: PlayerAction, name: string, arg?: string): void {
    const r = this.rec(id)
    if (LOADER_INFO[r.loader].proxy) throw new Error('Auf Proxys sind Spieleraktionen nicht verfügbar.')
    this.command(id, playerCommand(r.edition, action, name, arg))
  }

  // ---------- Dateien ----------
  files(id: string): ServerFiles {
    this.rec(id)
    return new ServerFiles(this.serverDir(id))
  }

  // ---------- Backups ----------
  backupDir(id: string): string {
    const r = this.rec(id)
    if (r.backup.dir) {
      if (!isAbsolute(r.backup.dir)) throw new Error('Der Backup-Ordner muss ein absoluter Pfad sein.')
      return join(r.backup.dir, 'TRM-Craft', id)
    }
    return join(this.d.dataDir, 'backups', id)
  }

  private saveHost(id: string): SaveHost {
    const r = this.rec(id)
    return {
      dir: this.serverDir(id),
      edition: r.edition,
      status: () => this.statusOf(id),
      command: (c) => this.command(id, c),
      onLine: (fn) => { const p = this.rt(id).proc; p.on('line', fn); return () => void p.off('line', fn) },
    }
  }

  backupsList(id: string): BackupInfo[] { return this.backups.list(this.backupDir(id)) }
  backupCreate(id: string, label?: string): Promise<BackupInfo> { return this.backups.create(this.saveHost(id), this.backupDir(id), this.rec(id).backup.keep, label) }
  backupRestore(id: string, file: string): Promise<void> { return this.backups.restore(this.saveHost(id), this.backupDir(id), this.rec(id).backup.keep, file) }
  backupDelete(id: string, file: string): void { this.backups.delete(this.backupDir(id), file) }

  // ---------- Welten ----------
  worldsList(id: string): Promise<WorldInfo[]> {
    if (this.rec(id).edition === 'bedrock') throw new Error('Weltverwaltung ist für Bedrock noch nicht verfügbar.')
    return listWorlds(this.serverDir(id))
  }

  private requireStopped(id: string) {
    const st = this.statusOf(id)
    if (st !== 'stopped' && st !== 'crashed') throw new Error('Stoppe den Server zuerst.')
  }

  async setActiveWorld(id: string, name: string): Promise<void> {
    this.requireStopped(id)
    if (!WORLD_NAME.test(name) || !(await listWorlds(this.serverDir(id))).some((w) => w.name === name)) throw new Error('Welt nicht gefunden.')
    this.setProperties(id, { 'level-name': name })
  }

  exportWorld(id: string, name: string, dest: string): Promise<void> {
    const host = this.saveHost(id)
    return import('./backups').then(({ withSaveLock }) => withSaveLock(host, () => exportWorld(this.serverDir(id), name, dest)))
  }

  importWorld(id: string, zipPath: string): Promise<string> {
    this.requireStopped(id)
    return importWorldZip(zipPath, this.serverDir(id), 'world')
  }

  async resetWorld(id: string, name: string): Promise<void> {
    this.requireStopped(id)
    // Vor dem Löschen immer sichern.
    await this.backupCreate(id, `vor-reset-${name}`)
    resetWorld(this.serverDir(id), name)
  }

  // ---------- Leistung ----------
  statsHistory(id: string): StatsSample[] {
    this.rec(id)
    return this.stats.get(id)
  }

  /** Startet die regelmäßige Messung (CPU, RAM, TPS). Wird von der App einmal aufgerufen. */
  startMonitoring(intervalMs = 5000): void {
    if (this.monitor) return
    this.monitor = setInterval(() => void this.sample(), intervalMs)
    this.reconciler = setInterval(() => void this.reconcilePlayers(), 10_000)
  }

  /**
   * Gleicht die Spielerliste alle 10 s mit dem echten Stand ab (Java: RCON `list`, danach Ping; Bedrock: `list`).
   * Die Logzeilen liefern nur sofortige Ereignisse, die Abfrage stellt sicher, dass die Liste stimmt.
   */
  async reconcilePlayers(): Promise<void> {
    for (const [id, rt] of this.runtimes) {
      const p = rt.proc
      this.checkIdle(id, rt)
      if (p.status !== 'running' || Date.now() - p.lastPlayerEventAt < 2500) continue
      const r = this.rec(id)
      try {
        if (rt.rcon) {
          const l = parseListOutput(await rconCommand(rt.rcon.port, rt.rcon.password, 'list'))
          rt.rconFails = 0
          if (l && Date.now() - p.lastPlayerEventAt >= 2500 && p.status === 'running') p.setPlayers(l.names)
        } else if (LOADER_INFO[r.loader].edition === 'bedrock') {
          rt.listWait = { until: Date.now() + 4000 }
          p.send('list')
        } else {
          const ping = await serverListPing(r.port)
          if (ping.online === 0 && p.players.size > 0) p.setPlayers([])
        }
      } catch {
        // Server startet gerade oder ist beschäftigt. Nach 3 Fehlschlägen hilft wenigstens der Ping bei „niemand online“.
        if (rt.rcon && ++rt.rconFails >= 3) { try { if ((await serverListPing(r.port)).online === 0 && p.players.size > 0) p.setPlayers([]) } catch { /* ignorieren */ } }
      }
    }
  }

  /** Live-Positionen der Spieler (nur Java mit RCON, nur solange der Server läuft). */
  async playerPositions(id: string): Promise<PlayerPos[]> {
    const rt = this.runtimes.get(id)
    if (!rt?.rcon || rt.proc.status !== 'running') return []
    const { port, password } = rt.rcon
    return readPositions([...rt.proc.players], (c) => rconCommand(port, password, c))
  }

  // ---------- Smart-Start ----------
  private smartOk(r: ServerRecord): boolean {
    return r.smartStart.enabled && LOADER_INFO[r.loader].edition === 'java' && !LOADER_INFO[r.loader].proxy && r.launch.type === 'jar'
  }

  /** Schläft der Server gerade (Listener belegt den Port)? */
  isSleeping(id: string): boolean { return !!this.runtimes.get(id)?.sleeper?.listening }

  /** Setzt den Schlaf-Listener für alle Server mit Smart-Start (beim App-Start und nach Änderungen). */
  async armSleepAll(): Promise<void> { for (const r of this.records) await this.armSleep(r.id) }

  async armSleep(id: string): Promise<void> {
    const r = this.records.find((x) => x.id === id)
    if (!r) return
    const rt = this.rt(id)
    await this.disarmSleep(id)
    if (!this.smartOk(r) || rt.proc.status !== 'stopped' || this.shuttingDown) { this.push(id); return }
    const sleeper = new SleepServer({
      port: r.port,
      motd: '💤 Server schläft – verbinde dich, um ihn zu wecken',
      kickText: 'Der Server wacht gerade auf. Bitte in ca. einer Minute noch einmal verbinden.',
      onWake: () => { void this.disarmSleep(id).then(() => this.start(id)).catch((e) => this.d.emit('servers.log', { id, line: `[TRM-Craft] Aufwecken fehlgeschlagen: ${e instanceof Error ? e.message : String(e)}` })) },
    })
    try { await sleeper.listen(); rt.sleeper = sleeper; this.d.emit('servers.log', { id, line: '[TRM-Craft] Smart-Start: Der Server schläft und wacht beim ersten Beitritt auf.' }) } catch { /* Port belegt: dann eben kein Schlafmodus */ }
    this.push(id)
  }

  async disarmSleep(id: string): Promise<void> {
    const rt = this.runtimes.get(id)
    if (!rt?.sleeper) return
    const s = rt.sleeper; rt.sleeper = undefined
    await s.close()
  }

  /** Läuft der Server leer, schläft er nach der eingestellten Zeit wieder ein. */
  private checkIdle(id: string, rt: Runtime, now = Date.now()) {
    const r = this.records.find((x) => x.id === id)
    if (!r || !this.smartOk(r) || rt.proc.status !== 'running') { rt.emptySince = undefined; return }
    if (rt.proc.players.size > 0) { rt.emptySince = undefined; return }
    rt.emptySince ??= now
    // TRM_SMART_IDLE_MS: nur für Tests (kurze Wartezeit)
    const waitMs = process.env.TRM_SMART_IDLE_MS ? Number(process.env.TRM_SMART_IDLE_MS) : r.smartStart.idleMinutes * 60_000
    if (now - rt.emptySince >= waitMs) {
      rt.emptySince = undefined
      this.d.emit('servers.log', { id, line: `[TRM-Craft] Smart-Start: ${r.smartStart.idleMinutes} Minuten ohne Spieler – der Server geht schlafen.` })
      void this.stop(id)
    }
  }

  /** Nur für Tests. */
  tickIdle(now: number): void { for (const [id, rt] of this.runtimes) this.checkIdle(id, rt, now) }

  stopMonitoring(): void {
    if (this.monitor) clearInterval(this.monitor)
    if (this.reconciler) clearInterval(this.reconciler)
    this.monitor = null
    this.reconciler = null
  }

  async sample(now = Date.now()): Promise<void> {
    const live = [...this.runtimes].filter(([, r]) => r.proc.status === 'running' && r.proc.pid)
    if (!live.length) return
    const stat = await (this.d.statReader ?? defaultStatReader)(live.map(([, r]) => r.proc.pid!))
    this.monitorTicks++
    for (const [id, rt] of live) {
      const cur = stat.get(rt.proc.pid!)
      if (!cur) continue
      const prev = this.prevStat.get(id)
      this.prevStat.set(id, { t: now, s: cur })
      const sample: StatsSample = { t: now, cpu: prev ? cpuPercent(prev.s, cur, now - prev.t) : 0, ramMb: Math.round(cur.rssBytes / 1048576), players: rt.proc.players.size, tps: rt.lastTps }
      this.stats.push(id, sample)
      this.d.emit('servers.stats', { id, sample })
      if (this.lowTps.feed(id, sample.tps)) {
        this.d.emit('servers.log', { id, line: `[TRM-Craft] Warnung: Die TPS liegen seit längerem unter 15 (${sample.tps}).` })
        this.d.onLowTps?.(id, sample.tps!)
      }
      // TPS alle 60 s abfragen (nur dort, wo der Befehl existiert).
      const loader = this.rec(id).loader
      if (this.monitorTicks % 12 === 0 && (loader === 'paper' || loader === 'purpur') && !rt.tpsPending) {
        rt.tpsPending = setTimeout(() => (rt.tpsPending = undefined), 3000)
        try { rt.proc.send('tps') } catch { clearTimeout(rt.tpsPending); rt.tpsPending = undefined }
      }
    }
    for (const id of this.prevStat.keys()) if (!live.some(([i]) => i === id)) this.prevStat.delete(id)
  }

  // ---------- Neustart mit Vorwarnung ----------
  async restartWithWarning(id: string, seconds: number, sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms))): Promise<void> {
    if (this.statusOf(id) === 'running' && seconds > 0) {
      // Warnungen bei der vollen Zeit sowie bei 30 und 10 Sekunden.
      const marks = [...new Set([seconds, 30, 10].filter((m) => m <= seconds))].sort((x, y) => y - x)
      for (const [i, left] of marks.entries()) {
        this.command(id, `say Der Server startet in ${left} Sekunden neu.`)
        await sleep((left - (marks[i + 1] ?? 0)) * 1000)
      }
    }
    await this.restart(id)
  }

  // ---------- Lebenszyklus der App ----------
  activeCount(): number {
    return [...this.runtimes.values()].filter((r) => r.proc.status === 'running' || r.proc.status === 'starting').length
  }

  announce(seconds: number): void {
    for (const [id, rt] of this.runtimes) {
      if (rt.proc.status === 'running') this.command(id, `say TRM-Craft wird aktualisiert. Der Server startet in ${seconds} Sekunden neu.`)
    }
  }

  /** Stoppt alle Server sauber. Mit `resume` werden die laufenden für den nächsten App-Start vorgemerkt. */
  async shutdownAll(resume = false): Promise<void> {
    this.shuttingDown = true
    for (const id of [...this.runtimes.keys()]) await this.disarmSleep(id)
    const running = [...this.runtimes].filter(([, r]) => r.proc.status === 'running' || r.proc.status === 'starting')
    this.resumeIds = resume ? running.map(([id]) => id) : []
    this.save()
    await Promise.all([...this.runtimes.values()].map(async (r) => (clearTimeout(r.restartTimer), r.proc.stop())))
  }

  async resume(): Promise<void> {
    const ids = new Set([...this.resumeIds, ...this.records.filter((r) => r.autostart).map((r) => r.id)])
    this.resumeIds = []
    this.save()
    for (const id of ids) if (this.records.some((r) => r.id === id)) await this.start(id).catch((e) => this.d.emit('servers.log', { id, line: `[TRM-Craft] Autostart fehlgeschlagen: ${e.message}` }))
  }
}
