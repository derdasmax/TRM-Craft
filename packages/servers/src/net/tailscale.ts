import { execFile } from 'node:child_process'
import type { TailscaleInfo } from '@trm/core'

export type ExecJson = (cmd: string, args: string[]) => Promise<{ code: number; stdout: string; stderr: string; missing?: boolean }>

const defaultExec: ExecJson = (cmd, args) =>
  new Promise((resolve) =>
    execFile(cmd, args, { windowsHide: true, timeout: 6000, maxBuffer: 4_000_000 }, (e, stdout, stderr) => {
      const err = e as (NodeJS.ErrnoException & { code?: string | number }) | null
      resolve({ code: err ? (typeof err.code === 'number' ? err.code : 1) : 0, stdout: String(stdout ?? ''), stderr: String(stderr ?? ''), missing: err?.code === 'ENOENT' })
    }),
  )

/** Wo die Tailscale-Kommandozeile üblicherweise liegt. */
export function tailscaleCandidates(platform: NodeJS.Platform): string[] {
  if (platform === 'win32') return ['tailscale', 'C:\\Program Files\\Tailscale\\tailscale.exe', 'C:\\Program Files (x86)\\Tailscale\\tailscale.exe']
  if (platform === 'darwin') return ['tailscale', '/Applications/Tailscale.app/Contents/MacOS/Tailscale']
  return ['tailscale', '/usr/bin/tailscale', '/usr/local/bin/tailscale']
}

/** Liest die Ausgabe von `tailscale status --json`. */
export function parseTailscaleStatus(json: string): TailscaleInfo {
  let data: { BackendState?: string; Self?: { TailscaleIPs?: string[]; DNSName?: string }; Health?: string[] }
  try { data = JSON.parse(json) } catch { return { installed: true, running: false, ips: [], error: 'Die Ausgabe von Tailscale war nicht lesbar.' } }
  const ips = (data.Self?.TailscaleIPs ?? []).filter((ip) => /^[0-9a-f:.]+$/i.test(ip))
  const running = data.BackendState === 'Running' && ips.length > 0
  const dnsName = data.Self?.DNSName?.replace(/\.$/, '') || undefined
  const state = data.BackendState
  const error = running ? undefined : state === 'NeedsLogin' ? 'Tailscale ist nicht angemeldet. Öffne Tailscale und melde dich an.' : state === 'Stopped' ? 'Tailscale ist ausgeschaltet. Schalte es in der Taskleiste ein.' : `Tailscale ist nicht verbunden (${state ?? 'unbekannt'}).`
  return { installed: true, running, ips, dnsName, error }
}

/** Prüft, ob Tailscale installiert und verbunden ist, und liest die eigene Tailscale-Adresse aus. */
export async function detectTailscale(exec: ExecJson = defaultExec, platform: NodeJS.Platform = process.platform): Promise<TailscaleInfo> {
  let found = false
  for (const cmd of tailscaleCandidates(platform)) {
    const r = await exec(cmd, ['status', '--json'])
    if (r.missing) continue
    found = true
    if (r.stdout.trim().startsWith('{')) return parseTailscaleStatus(r.stdout)
    if (r.code !== 0) return { installed: true, running: false, ips: [], error: (r.stderr || 'Tailscale antwortet nicht.').trim().slice(0, 200) }
  }
  return found ? { installed: true, running: false, ips: [], error: 'Tailscale antwortet nicht.' } : { installed: false, running: false, ips: [] }
}
