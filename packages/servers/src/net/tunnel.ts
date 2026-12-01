import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process'
import { chmodSync, existsSync, mkdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { z } from 'zod'
import type { TunnelEntry, TunnelState } from '@trm/core'
import { assertAllowedUrl, downloadFile, fetchJson, type FetchLike } from '../download'

const ReleaseSchema = z.object({ assets: z.array(z.object({ name: z.string(), browser_download_url: z.string().url(), digest: z.string().nullable().optional() })) })

/** Wählt die Windows-x64-Datei des playit-Agenten (signierte Variante bevorzugt). */
export function pickPlayitAsset(assets: { name: string; browser_download_url: string; digest?: string | null }[]) {
  // playit 2.0 liefert mehrere Programme (playit-, playitd-, playitd-tray-, playit-gui-). Nur die Kommandozeile `playit-windows-x86_64[-signed].exe` startet auch ohne Dienst (portabel).
  const win = assets.filter((a) => /^playit-windows-(x86_64|amd64)(-signed)?\.exe$/i.test(a.name))
  const a = win.find((x) => /signed/i.test(x.name)) ?? win[0]
  if (!a) return null
  const sha = /^sha256:([0-9a-f]{64})$/i.exec(a.digest ?? '')?.[1]
  return { name: a.name, url: a.browser_download_url, sha256: sha }
}

// eslint-disable-next-line no-control-regex
const ANSI = /\x1b\[[\d;]*[A-Za-z]/g
/** Liest den Link zum Verbinden mit dem playit.gg-Konto. Nur Links auf playit.gg werden akzeptiert. */
export function parseClaimUrl(line: string): string | undefined {
  const m = /https:\/\/(?:www\.)?playit\.gg\/[^\s"'<>]+/.exec(line.replace(ANSI, ''))
  return m?.[0]
}

const RunData = z.object({
  status: z.string().optional(),
  data: z.object({
    agent_id: z.string().optional(),
    tunnels: z.array(z.object({
      name: z.string().nullable().optional(),
      display_address: z.string(),
      port_type: z.string().optional(),
      tunnel_type: z.string().nullable().optional(),
    })),
  }),
})

/** Liest den Geheimschlüssel des Agenten (playit.toml) aus dem Konfigurationsordner. */
export function readPlayitSecret(file: string): string | undefined {
  try { return /secret_key\s*=\s*"([^"]+)"/.exec(readFileSync(file, 'utf8'))?.[1] } catch { return undefined }
}

/** Beitrittsadressen aus der Antwort von /v1/agents/rundata (display_address enthält bei Bedarf schon den Port). */
export function parseTunnelAddresses(json: unknown): { address: string; name?: string; proto: string }[] {
  const r = RunData.safeParse(json)
  if (!r.success) return []
  return r.data.data.tunnels.map((t) => ({ address: t.display_address, name: t.name ?? undefined, proto: t.port_type ?? 'tcp' }))
}

/** Ein Tunnel, den TRM-Craft bei playit.gg haben möchte. */
export interface WantedTunnel {
  key: string
  /** Name bei playit.gg. Daran erkennt TRM-Craft, dass der Tunnel schon existiert. */
  name: string
  kind: 'tcp' | 'udp' | 'minecraft-java' | 'minecraft-bedrock'
  localPort: number
  /** Der Agent meldet dem lokalen Dienst die echte Absender-Adresse (PROXY-Protokoll v2). Nur für SFTP. */
  proxyProtocol?: boolean
}

/** Übersetzt Fehlercodes der playit-API in verständliche Sätze. */
export function explainCreateError(code: string): { status: TunnelEntry['status']; message: string } {
  if (/Premium/i.test(code)) return { status: 'needs-premium', message: 'Dafür braucht dein playit.gg-Konto Premium (ca. 3 $ im Monat). Der Minecraft-Java- und Bedrock-Tunnel gehen kostenlos, ein eigener TCP-Tunnel (SFTP) nicht. Kostenlose Alternative: Tailscale.' }
  if (code === 'RequiresVerifiedAccount') return { status: 'error', message: 'Bestätige zuerst deine E-Mail-Adresse bei playit.gg.' }
  if (code === 'AgentVersionTooOld') return { status: 'error', message: 'Der playit-Agent ist zu alt. Entferne ihn unter Netzwerk und starte neu, dann lädt TRM-Craft die neueste Version.' }
  if (code === 'no-secret') return { status: 'pending', message: 'Warte darauf, dass du den Agenten im Browser mit deinem playit.gg-Konto verbindest.' }
  return { status: 'error', message: `playit.gg hat den Tunnel abgelehnt (${code}).` }
}

export interface TunnelDeps {
  /** Pfad zur playit.toml. Standard unter Windows: %LOCALAPPDATA%\playit_gg\playit.toml. */
  secretFile?: string
  dir: string
  emit: (s: TunnelState) => void
  fetchImpl?: FetchLike
  download?: typeof downloadFile
  /** Sicherer Speicher (Windows-Schlüsselspeicher) für den Agent-Schlüssel. */
  vault?: { get: () => string | null; set: (v: string) => void }
  /** Wird einmal je neuem Verbindungslink aufgerufen (öffnet den Browser). */
  openUrl?: (url: string) => void
  /** Wartezeiten vor dem Neustart nach einem Absturz (ms). Nur für Tests änderbar. */
  restartDelays?: number[]
  /** Nur für Tests: andere Adresse der playit-API (z. B. ein lokaler Ersatz-Server). */
  apiBase?: string
  /** Nur für Tests. */
  command?: (exe: string) => { cmd: string; args: string[] }
}

type Api<T> = { ok: true; data: T } | { ok: false; code: string }

export class PlayitTunnel {
  private child: ChildProcessWithoutNullStreams | null = null
  private s: TunnelState = { status: 'stopped', lines: [] }
  private wantRunning = false
  private restartTimer: ReturnType<typeof setTimeout> | null = null
  private restartCount = 0
  private startedAt = 0
  private opened = new Set<string>()
  private wanted: WantedTunnel[] = []
  private entries = new Map<string, TunnelEntry>()
  private inflight: Promise<void> | null = null
  private dirty = false
  private pollTimer: ReturnType<typeof setInterval> | null = null
  constructor(private readonly d: TunnelDeps) {}

  get state(): TunnelState { return this.s }
  private set(p: Partial<TunnelState>) { this.s = { ...this.s, ...p }; this.d.emit(this.s) }

  /** Welche Tunnel bei playit.gg vorhanden sein sollen. Wird sofort abgeglichen, falls der Agent verbunden ist. */
  setWanted(list: WantedTunnel[]): void {
    if (JSON.stringify(list) === JSON.stringify(this.wanted) && this.s.tunnels) { void this.refresh(); return }
    const keys = new Set(list.map((w) => w.key))
    for (const k of [...this.entries.keys()]) if (!keys.has(k)) this.entries.delete(k)
    for (const w of list) if (!this.entries.has(w.key)) this.entries.set(w.key, { key: w.key, name: w.name, status: 'pending' })
    this.wanted = list
    this.set({ tunnels: list.map((w) => this.entries.get(w.key)!) })
    void this.refresh()
  }

  /** Nach einem Fehler oder einer Premium-Meldung erneut versuchen (z. B. nachdem Premium gebucht wurde). */
  retryTunnels(): void {
    for (const w of this.wanted) this.entries.set(w.key, { key: w.key, name: w.name, status: 'pending' })
    this.set({ tunnels: this.wanted.map((w) => this.entries.get(w.key)!) })
    void this.refresh()
  }

  /** Startet den Agenten nur, wenn er nicht schon laufen soll (der Neustart nach Abstürzen läuft von selbst). */
  async ensure(): Promise<void> { if (!this.wantRunning) await this.start() }

  async start(): Promise<void> {
    this.wantRunning = true
    if (this.restartTimer) { clearTimeout(this.restartTimer); this.restartTimer = null }
    if (this.child) return
    const exe = join(this.d.dir, 'playit-cli.exe')
    try {
      if (!existsSync(exe) && !this.d.command) {
        this.set({ status: 'downloading', lines: [], error: undefined, claimUrl: undefined })
        const rel = ReleaseSchema.parse(await fetchJson('https://api.github.com/repos/playit-cloud/playit-agent/releases/latest', this.d.fetchImpl))
        const asset = pickPlayitAsset(rel.assets)
        if (!asset) throw new Error('Für Windows wurde kein playit-Agent gefunden.')
        mkdirSync(this.d.dir, { recursive: true })
        // Prüfsumme (SHA-256) aus der GitHub-Veröffentlichung: Stimmt sie nicht, wird die Datei verworfen.
        await (this.d.download ?? downloadFile)({ url: asset.url, dest: exe, sha256: asset.sha256, fetchImpl: this.d.fetchImpl })
        try { chmodSync(exe, 0o755) } catch { /* Windows */ }
      }
      this.set({ status: 'starting', lines: [], error: undefined, claimUrl: undefined })
      mkdirSync(this.d.dir, { recursive: true })
      const { cmd, args } = this.d.command?.(exe) ?? { cmd: exe, args: ['-s'] }
      const child = spawn(cmd, args, { cwd: this.d.dir, windowsHide: true })
      this.child = child
      this.startedAt = Date.now()
      const feed = (b: Buffer) => {
        for (const raw of b.toString('utf8').split(/\r?\n/)) {
          const line = raw.replace(ANSI, '').trim()
          if (!line) continue
          const claim = parseClaimUrl(line)
          if (claim && !this.opened.has(claim)) { this.opened.add(claim); try { this.d.openUrl?.(claim) } catch { /* ignorieren */ } }
          this.set({ lines: [...this.s.lines.slice(-49), line], claimUrl: claim ?? this.s.claimUrl, status: /tunnel running|control address|program approved|setup complete|agent.*(running|connected)|connected to/i.test(line) ? 'running' : this.s.status })
        }
      }
      // playit 2.0 meldet "läuft" nicht ausdrücklich: Läuft der Agent 12 s ohne offenen Verbindungslink, gilt er als verbunden.
      if (this.pollTimer) clearInterval(this.pollTimer)
      this.pollTimer = setInterval(() => void this.refresh(), 10_000)
      const ready = setTimeout(() => { if (this.child === child && this.s.status === 'starting' && !this.s.claimUrl) this.set({ status: 'running' }) }, 12_000)
      child.stdout.on('data', feed)
      child.stderr.on('data', feed)
      child.once('error', (e) => { this.child = null; this.set({ status: 'error', error: e.message }); this.scheduleRestart() })
      child.once('close', (code) => {
        clearTimeout(ready)
        if (this.pollTimer) { clearInterval(this.pollTimer); this.pollTimer = null }
        if (this.child === child) this.child = null
        this.set({ addresses: undefined, ...(this.s.status === 'error' ? {} : { status: this.wantRunning ? 'starting' : 'stopped', error: code && this.wantRunning ? `Der Agent wurde beendet (Code ${code}) und startet neu.` : undefined }) })
        this.scheduleRestart()
      })
    } catch (e) {
      this.set({ status: 'error', error: e instanceof Error ? e.message : String(e) })
      this.scheduleRestart()
    }
  }

  /** Startet den Agenten nach einem Absturz neu: nach 3 s, dann 10 s, 30 s, danach jede Minute. Stabil gelaufene Zeit setzt das zurück. */
  private scheduleRestart(): void {
    if (!this.wantRunning || this.restartTimer) return
    if (this.startedAt && Date.now() - this.startedAt > 120_000) this.restartCount = 0
    const delays = this.d.restartDelays ?? [3_000, 10_000, 30_000, 60_000]
    const delay = delays[Math.min(this.restartCount, delays.length - 1)]!
    this.restartCount++
    this.set({ restarts: (this.s.restarts ?? 0) + 1 })
    this.restartTimer = setTimeout(() => { this.restartTimer = null; if (this.wantRunning && !this.child) void this.start() }, delay)
  }

  private secret(): string | undefined {
    const file = this.d.secretFile ?? (process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, 'playit_gg', 'playit.toml') : undefined)
    const fromFile = file ? readPlayitSecret(file) : undefined
    const saved = this.d.vault?.get() ?? undefined
    // Der Agent legt den Schlüssel selbst ab. Wir sichern eine verschlüsselte Kopie im Windows-Schlüsselspeicher und nutzen die für die API.
    if (fromFile && fromFile !== saved) { try { this.d.vault?.set(fromFile) } catch { /* Schlüsselspeicher nicht verfügbar */ } }
    return saved ?? fromFile
  }

  private async api<T>(path: string, body: unknown): Promise<Api<T>> {
    const secret = this.secret()
    if (!secret) return { ok: false, code: 'no-secret' }
    try {
      const url = `${this.d.apiBase ?? 'https://api.playit.gg'}${path}`
      assertAllowedUrl(url)
      const res = await (this.d.fetchImpl ?? fetch)(url, { method: 'POST', headers: { authorization: `Agent-Key ${secret}`, 'content-type': 'application/json', 'user-agent': 'TRM-Craft' }, body: JSON.stringify(body) })
      const json = (await res.json().catch(() => null)) as { status?: string; data?: unknown } | null
      if (json?.status === 'success') return { ok: true, data: json.data as T }
      const data = json?.data
      const code = typeof data === 'string' ? data : data && typeof data === 'object' && 'type' in data ? String((data as { type: unknown }).type) : `HTTP ${res.status}`
      return { ok: false, code }
    } catch (e) { return { ok: false, code: e instanceof Error ? e.message : String(e) } }
  }

  /** Fragt bei playit.gg ab, welche Tunnel es gibt, legt fehlende an und zeigt die Adressen. Läuft nie doppelt gleichzeitig. */
  refresh(): Promise<void> {
    // Wer währenddessen etwas ändert (z. B. neue Wunsch-Tunnel), löst genau einen weiteren Durchlauf aus; der Aufrufer wartet auf beide.
    if (this.inflight) { this.dirty = true; return this.inflight }
    this.inflight = (async () => {
      do { this.dirty = false; await this.refreshOnce() } while (this.dirty)
    })().finally(() => { this.inflight = null })
    return this.inflight
  }

  private async refreshOnce(): Promise<void> {
    if (!this.child && !this.d.command) return
    try {
      const rd = await this.api<unknown>('/v1/agents/rundata', {})
      if (!rd.ok) return
      const parsed = RunData.safeParse({ data: rd.data })
      if (!parsed.success) return
      let { tunnels } = parsed.data.data
      const agentId = parsed.data.data.agent_id
      let created = false
      for (const w of this.wanted) {
        const cur = this.entries.get(w.key)
        if (cur && cur.status !== 'pending') {
          const ex = tunnels.find((t) => t.name === w.name)
          if (ex && ex.display_address !== cur.address) this.entries.set(w.key, { ...cur, status: 'ok', address: ex.display_address, message: undefined })
          continue
        }
        const ex = tunnels.find((t) => t.name === w.name)
        if (ex) { this.entries.set(w.key, { key: w.key, name: w.name, status: 'ok', address: ex.display_address }); continue }
        if (!agentId) continue
        const r = await this.createTunnel(agentId, w)
        if (r.ok) created = true
        else this.entries.set(w.key, { key: w.key, name: w.name, ...explainCreateError(r.code) })
      }
      if (created) {
        const again = await this.api<unknown>('/v1/agents/rundata', {})
        const p2 = again.ok ? RunData.safeParse({ data: again.data }) : null
        if (p2?.success) tunnels = p2.data.data.tunnels
        for (const w of this.wanted) {
          const ex = tunnels.find((t) => t.name === w.name)
          if (ex) this.entries.set(w.key, { key: w.key, name: w.name, status: 'ok', address: ex.display_address })
        }
      }
      const addresses = tunnels.map((t) => ({ address: t.display_address, name: t.name ?? undefined, proto: t.port_type ?? 'tcp' }))
      const list = this.wanted.map((w) => this.entries.get(w.key)!).filter(Boolean)
      if (JSON.stringify(addresses) !== JSON.stringify(this.s.addresses ?? []) || JSON.stringify(list) !== JSON.stringify(this.s.tunnels ?? [])) {
        this.set({ addresses, tunnels: list, ...(this.s.status !== 'running' && (this.child || this.d.command) ? { status: 'running' as const } : {}) })
      }
    } catch { /* nächster Versuch in 10 s */ }
  }

  private async createTunnel(agentId: string, w: WantedTunnel): Promise<Api<unknown>> {
    const udp = w.kind === 'udp' || w.kind === 'minecraft-bedrock'
    const body = (proxy: boolean) => ({
      name: w.name,
      tunnel_type: w.kind === 'minecraft-java' || w.kind === 'minecraft-bedrock' ? w.kind : null,
      port_type: udp ? 'udp' : 'tcp',
      port_count: 1,
      origin: { type: 'agent', data: { agent_id: agentId, local_ip: '127.0.0.1', local_port: w.localPort } },
      enabled: true,
      alloc: null,
      firewall_id: null,
      proxy_protocol: proxy ? 'proxy-protocol-v2' : null,
    })
    const first = await this.api<unknown>('/tunnels/create', body(!!w.proxyProtocol))
    // Lehnt playit die Einstellung „echte Absender-Adresse“ ab, legen wir den Tunnel ohne sie an. Er funktioniert dann trotzdem.
    if (!first.ok && w.proxyProtocol && !/Premium|Verified|AgentVersion|no-secret/i.test(first.code)) return this.api<unknown>('/tunnels/create', body(false))
    return first
  }

  stop(): void {
    this.wantRunning = false
    if (this.restartTimer) { clearTimeout(this.restartTimer); this.restartTimer = null }
    if (this.pollTimer) { clearInterval(this.pollTimer); this.pollTimer = null }
    this.child?.kill()
    this.child = null
    this.set({ status: 'stopped' })
  }
}
