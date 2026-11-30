import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process'
import { chmodSync, existsSync, mkdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { z } from 'zod'
import type { TunnelState } from '@trm/core'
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
    tunnels: z.array(z.object({
      assigned_domain: z.string(),
      custom_domain: z.string().nullable().optional(),
      port: z.object({ from: z.number(), to: z.number() }),
      proto: z.string(),
      local_port: z.number(),
      tunnel_type: z.string().nullable().optional(),
    })),
  }),
})

/** Liest den Geheimschlüssel des Agenten (playit.toml) aus dem Konfigurationsordner. */
export function readPlayitSecret(file: string): string | undefined {
  try { return /secret_key\s*=\s*"([^"]+)"/.exec(readFileSync(file, 'utf8'))?.[1] } catch { return undefined }
}

/** Beitrittsadressen aus der Antwort von /v1/agents/rundata. Minecraft-Java-Tunnel brauchen keinen Port, alle anderen schon. */
export function parseTunnelAddresses(json: unknown): { address: string; localPort: number; proto: string }[] {
  const r = RunData.safeParse(json)
  if (!r.success) return []
  return r.data.data.tunnels.map((t) => {
    const host = t.custom_domain || t.assigned_domain
    const java = /minecraft-java/i.test(t.tunnel_type ?? '')
    return { address: java ? host : `${host}:${t.port.from}`, localPort: t.local_port, proto: t.proto }
  })
}

export interface TunnelDeps {
  /** Pfad zur playit.toml. Standard unter Windows: %LOCALAPPDATA%\playit_gg\playit.toml. */
  secretFile?: string
  dir: string
  emit: (s: TunnelState) => void
  fetchImpl?: FetchLike
  download?: typeof downloadFile
  /** Nur für Tests. */
  command?: (exe: string) => { cmd: string; args: string[] }
}

export class PlayitTunnel {
  private child: ChildProcessWithoutNullStreams | null = null
  private s: TunnelState = { status: 'stopped', lines: [] }
  constructor(private readonly d: TunnelDeps) {}

  get state(): TunnelState { return this.s }
  private set(p: Partial<TunnelState>) { this.s = { ...this.s, ...p }; this.d.emit(this.s) }

  async start(): Promise<void> {
    if (this.child) return
    const exe = join(this.d.dir, 'playit-cli.exe')
    try {
      if (!existsSync(exe) && !this.d.command) {
        this.set({ status: 'downloading', lines: [], error: undefined, claimUrl: undefined })
        const rel = ReleaseSchema.parse(await fetchJson('https://api.github.com/repos/playit-cloud/playit-agent/releases/latest', this.d.fetchImpl))
        const asset = pickPlayitAsset(rel.assets)
        if (!asset) throw new Error('Für Windows wurde kein playit-Agent gefunden.')
        mkdirSync(this.d.dir, { recursive: true })
        await (this.d.download ?? downloadFile)({ url: asset.url, dest: exe, sha256: asset.sha256, fetchImpl: this.d.fetchImpl })
        try { chmodSync(exe, 0o755) } catch { /* Windows */ }
      }
      this.set({ status: 'starting', lines: [], error: undefined, claimUrl: undefined })
      const { cmd, args } = this.d.command?.(exe) ?? { cmd: exe, args: ['-s'] }
      const child = spawn(cmd, args, { cwd: this.d.dir, windowsHide: true })
      this.child = child
      const feed = (b: Buffer) => {
        for (const raw of b.toString('utf8').split(/\r?\n/)) {
          const line = raw.replace(ANSI, '').trim()
          if (!line) continue
          const claim = parseClaimUrl(line)
          this.set({ lines: [...this.s.lines.slice(-49), line], claimUrl: claim ?? this.s.claimUrl, status: /tunnel running|control address|program approved|setup complete|agent.*(running|connected)|connected to/i.test(line) ? 'running' : this.s.status })
        }
      }
      // playit 2.0 meldet "läuft" nicht ausdrücklich: Läuft der Agent 12 s ohne offenen Verbindungslink, gilt er als verbunden.
      const poll = setInterval(() => void this.refreshAddresses(), 10_000)
      child.once('close', () => { clearInterval(poll); this.set({ addresses: undefined }) })
      const ready = setTimeout(() => { if (this.child === child && this.s.status === 'starting' && !this.s.claimUrl) this.set({ status: 'running' }) }, 12_000)
      child.once('close', () => clearTimeout(ready))
      child.stdout.on('data', feed)
      child.stderr.on('data', feed)
      child.once('error', (e) => { this.child = null; this.set({ status: 'error', error: e.message }) })
      child.once('close', (code) => { this.child = null; this.set(this.s.status === 'error' ? {} : { status: 'stopped', error: code ? `Der Agent wurde beendet (Code ${code}).` : undefined }) })
    } catch (e) {
      this.set({ status: 'error', error: e instanceof Error ? e.message : String(e) })
    }
  }

  /** Fragt bei playit.gg ab, welche Tunnel es gibt, und zeigt deren Adressen an. */
  async refreshAddresses(): Promise<void> {
    const file = this.d.secretFile ?? (process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, 'playit_gg', 'playit.toml') : undefined)
    const secret = file ? readPlayitSecret(file) : undefined
    if (!secret || !this.child) return
    try {
      const url = 'https://api.playit.gg/v1/agents/rundata'
      assertAllowedUrl(url)
      const res = await (this.d.fetchImpl ?? fetch)(url, { method: 'POST', headers: { authorization: `Agent-Key ${secret}`, 'content-type': 'application/json', 'user-agent': 'TRM-Craft' }, body: '{}' })
      if (!res.ok) return
      const addresses = parseTunnelAddresses(await res.json())
      if (JSON.stringify(addresses) !== JSON.stringify(this.s.addresses ?? [])) this.set({ addresses, ...(addresses.length && this.s.status !== 'running' ? { status: 'running' as const } : {}) })
    } catch { /* nächster Versuch in 10 s */ }
  }

  stop(): void {
    this.child?.kill()
    this.child = null
    this.set({ status: 'stopped' })
  }
}
