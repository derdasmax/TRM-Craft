import { execFile } from 'node:child_process'
import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, readFileSync, readdirSync, renameSync, statSync, writeFileSync } from 'node:fs'
import { basename, dirname, join } from 'node:path'
import yauzl from 'yauzl'
import type { ModVerdict, SecurityFinding, SecurityOrigin, SecurityRulesInfo, SecurityVerdict } from '@trm/core'
import { assertAllowedUrl, type FetchLike } from './download'
import bundled from '../security/rules.json'

export interface SecurityRule { id: string; title: string; detail: string; weight: number; critical?: boolean; vuln?: boolean; anyOf?: string[]; allOf?: string[][]; regex?: string; entryNames?: string[] }
export interface SecurityRules { version: string; date: string; rules: SecurityRule[] }
export const BUNDLED_RULES = bundled as unknown as SecurityRules
export const RULES_URL = 'https://raw.githubusercontent.com/derdasmax/TRM-Craft/main/packages/servers/security/rules.json'

const MAX_ENTRY = 4 * 1024 * 1024
const MAX_TOTAL = 60 * 1024 * 1024

/** Aus dem Inhalt einer Datei erkennbare Dinge: Eintragsnamen und der gesamte lesbare Text (Klassen sind ASCII-nah). */
interface JarContent { names: string[]; text: string; classCount: number; shortClasses: number; log4jVersion?: string }

function readJar(path: string): Promise<JarContent> {
  return new Promise((resolve, reject) => {
    yauzl.open(path, { lazyEntries: true, autoClose: true }, (err, zip) => {
      if (err || !zip) return reject(err ?? new Error('Keine gültige ZIP/JAR-Datei.'))
      const out: JarContent = { names: [], text: '', classCount: 0, shortClasses: 0 }
      const chunks: string[] = []
      let total = 0
      zip.on('error', reject)
      zip.on('end', () => { out.text = chunks.join('\n'); resolve(out) })
      zip.on('entry', (e: yauzl.Entry) => {
        out.names.push(e.fileName)
        if (e.fileName.endsWith('.class')) { out.classCount++; if (/\/[^/]{1,2}\.class$/.test(e.fileName) || /^[^/]{1,2}\.class$/.test(e.fileName)) out.shortClasses++ }
        const readable = /\.(class|json|properties|yml|yaml|txt|xml|toml|MF|js|bat|cmd|sh)$/i.test(e.fileName) || /pom\.properties$/.test(e.fileName)
        if (!readable || e.uncompressedSize > MAX_ENTRY || total > MAX_TOTAL) return zip.readEntry()
        zip.openReadStream(e, (er, stream) => {
          if (er || !stream) return zip.readEntry()
          const bufs: Buffer[] = []
          stream.on('data', (b: Buffer) => bufs.push(b))
          stream.on('error', () => zip.readEntry())
          stream.on('end', () => {
            const buf = Buffer.concat(bufs); total += buf.length
            const s = buf.toString('latin1')
            chunks.push(e.fileName.endsWith('.class') ? s : s)
            const m = /log4j-core\/pom\.properties$/.test(e.fileName) ? /version=([\d.]+)/.exec(s) : null
            if (m) out.log4jVersion = m[1]
            zip.readEntry()
          })
        })
      })
      zip.readEntry()
    })
  })
}

const cmpVersion = (a: string, b: string) => { const x = a.split('.').map(Number), y = b.split('.').map(Number); for (let i = 0; i < 3; i++) { const d = (x[i] ?? 0) - (y[i] ?? 0); if (d) return d } return 0 }

/** Wendet die Regeln auf den Inhalt an und gibt die Funde zurück. */
export function applyRules(c: JarContent, rules: SecurityRule[]): SecurityFinding[] {
  const out: SecurityFinding[] = []
  const names = c.names.join('\n')
  for (const r of rules) {
    let hit = false
    if (r.anyOf) hit = r.anyOf.some((n) => c.text.includes(n) || names.includes(n))
    if (r.allOf) hit = r.allOf.every((group) => group.some((n) => c.text.includes(n) || names.includes(n)))
    if (r.regex) { try { hit = new RegExp(r.regex).test(c.text) } catch { hit = false } }
    if (r.entryNames) hit = c.names.some((n) => r.entryNames!.some((x) => n.toLowerCase().endsWith(x)))
    if (r.vuln && r.id === 'log4j') hit = !!c.log4jVersion && cmpVersion(c.log4jVersion, '2.14.1') <= 0 && cmpVersion(c.log4jVersion, '2.0') >= 0
    if (hit) out.push({ id: r.id, title: r.title, detail: r.detail, weight: r.weight, critical: r.critical, vuln: r.vuln })
  }
  // Stark verschleierte Namen (fast nur Ein-/Zwei-Buchstaben-Klassen) sind nur ein schwacher Hinweis.
  if (c.classCount > 30 && c.shortClasses / c.classCount > 0.7) out.push({ id: 'obfuscated', title: 'Stark verschleierter Code', detail: 'Fast alle Klassen haben Ein-Buchstaben-Namen. Das nutzen auch harmlose Programme, um Platz zu sparen, es erschwert aber die Prüfung.', weight: 2 })
  return out
}

/** Entscheidet die Ampel. Bekannte Herkunft (Modrinth/CurseForge) mildert schwache Funde, aber nie eine kritische Spur. */
export function decide(findings: SecurityFinding[], origin: SecurityOrigin): { verdict: SecurityVerdict; summary: string } {
  const critical = findings.find((f) => f.critical)
  const score = findings.filter((f) => !f.vuln).reduce((n, f) => n + f.weight, 0)
  const known = origin.kind !== 'unbekannt'
  const vuln = findings.find((f) => f.vuln)
  if (critical) return { verdict: 'red', summary: `Gefährlich: ${critical.title}. ${critical.detail}` }
  if (score >= 8) { const top = [...findings].sort((a, b) => b.weight - a.weight)[0]!; return { verdict: 'red', summary: `Verdächtig: ${top.title}. ${top.detail}` } }
  if (vuln) return { verdict: 'yellow', summary: `${vuln.title}. ${vuln.detail}` }
  if (known) return { verdict: 'green', summary: `Bekannt (${origin.kind === 'modrinth' ? 'Modrinth' : 'CurseForge'}${origin.version ? `, Version ${origin.version}` : ''}) und unauffällig.` }
  if (score >= 3) { const top = [...findings].sort((a, b) => b.weight - a.weight)[0]!; return { verdict: 'yellow', summary: `Unbekannte Herkunft und auffällig: ${top.title}. ${top.detail}` } }
  return { verdict: 'yellow', summary: 'Unbekannte Herkunft: Die Datei ist weder bei Modrinth noch bei CurseForge bekannt. Im Inhalt wurde nichts Auffälliges gefunden.' }
}

export const sha1File = (p: string) => createHash('sha1').update(readFileSync(p)).digest('hex')

/** CurseForge-Fingerprint: MurmurHash2 (32 Bit, Seed 1) über die Datei ohne Leerraum (Bytes 9, 10, 13, 32). */
export function curseFingerprint(buf: Buffer): number {
  const data = buf.filter((b) => b !== 9 && b !== 10 && b !== 13 && b !== 32)
  const m = 0x5bd1e995; const len = data.length
  let h = (1 ^ len) >>> 0; let i = 0
  const mul = (a: number, b: number) => Number((BigInt(a >>> 0) * BigInt(b >>> 0)) & 0xffffffffn) >>> 0
  while (len - i >= 4) {
    let k = data[i]! | (data[i + 1]! << 8) | (data[i + 2]! << 16) | (data[i + 3]! << 24)
    k = mul(k >>> 0, m); k ^= k >>> 24; k = mul(k, m); h = mul(h, m); h = (h ^ k) >>> 0; i += 4
  }
  switch (len - i) { case 3: h ^= data[i + 2]! << 16; /* falls through */ case 2: h ^= data[i + 1]! << 8; /* falls through */ case 1: h ^= data[i]!; h = mul(h >>> 0, m) }
  h ^= h >>> 13; h = mul(h >>> 0, m); h ^= h >>> 15
  return h >>> 0
}

export interface SecurityDeps { fetchImpl?: FetchLike; curseKey?: () => string | null; defender?: boolean; platform?: NodeJS.Platform }

/** Fragt Modrinth (sha1) und, mit Schlüssel, CurseForge (Fingerprint) nach den Dateien. */
export async function lookupOrigins(files: { sha1: string; buf?: Buffer }[], d: SecurityDeps = {}): Promise<Map<string, SecurityOrigin>> {
  const out = new Map<string, SecurityOrigin>()
  const f = d.fetchImpl ?? fetch
  try {
    const url = 'https://api.modrinth.com/v2/version_files'
    assertAllowedUrl(url)
    const res = await f(url, { method: 'POST', headers: { 'content-type': 'application/json', 'user-agent': 'TRM-Craft' }, body: JSON.stringify({ hashes: files.map((x) => x.sha1), algorithm: 'sha1' }) })
    if (res.ok) { const j = (await res.json()) as Record<string, { project_id?: string; version_number?: string }>; for (const [h, v] of Object.entries(j)) out.set(h, { kind: 'modrinth', projectId: v.project_id, version: v.version_number }) }
  } catch { /* offline: Herkunft bleibt unbekannt */ }
  const key = d.curseKey?.()
  const missing = files.filter((x) => !out.has(x.sha1) && x.buf)
  if (key && missing.length) {
    try {
      const url = 'https://api.curseforge.com/v1/fingerprints'
      assertAllowedUrl(url)
      const prints = new Map(missing.map((x) => [curseFingerprint(x.buf!), x.sha1]))
      const res = await f(url, { method: 'POST', headers: { 'content-type': 'application/json', 'x-api-key': key, 'user-agent': 'TRM-Craft' }, body: JSON.stringify({ fingerprints: [...prints.keys()] }) })
      if (res.ok) { const j = (await res.json()) as { data?: { exactMatches?: { id?: number; file?: { fileFingerprint?: number; displayName?: string } }[] } }; for (const m of j.data?.exactMatches ?? []) { const sha = prints.get(m.file?.fileFingerprint ?? -1); if (sha) out.set(sha, { kind: 'curseforge', projectId: String(m.id ?? ''), version: m.file?.displayName }) } }
    } catch { /* ignorieren */ }
  }
  return out
}

/** Optional: lässt Windows Defender die Datei zusätzlich prüfen. Nur unter Windows. */
export function defenderScan(file: string, platform: NodeJS.Platform = process.platform): Promise<'sauber' | 'bedroht' | 'nicht verfügbar'> {
  if (platform !== 'win32') return Promise.resolve('nicht verfügbar')
  const roots = [join(process.env.ProgramFiles ?? 'C:\\Program Files', 'Windows Defender', 'MpCmdRun.exe')]
  try { const pd = join(process.env.ProgramData ?? 'C:\\ProgramData', 'Microsoft', 'Windows Defender', 'Platform'); for (const v of readdirSync(pd).sort().reverse()) roots.push(join(pd, v, 'MpCmdRun.exe')) } catch { /* nicht vorhanden */ }
  const exe = roots.find((r) => existsSync(r))
  if (!exe) return Promise.resolve('nicht verfügbar')
  return new Promise((resolve) => execFile(exe, ['-Scan', '-ScanType', '3', '-File', file, '-DisableRemediation'], { timeout: 120_000, windowsHide: true }, (e) => resolve(!e ? 'sauber' : (e as { code?: number }).code === 2 ? 'bedroht' : 'nicht verfügbar')))
}

/** Prüft Dateien, merkt sich die Ergebnisse je Server und verschiebt Gefährliches in die Quarantäne. */
export class SecurityService {
  private rules: SecurityRules
  private source: SecurityRulesInfo['source'] = 'eingebaut'
  constructor(private readonly d: SecurityDeps & { rulesFile?: string }) {
    this.rules = this.loadRules()
  }
  private loadRules(): SecurityRules {
    try {
      if (this.d.rulesFile && existsSync(this.d.rulesFile)) {
        const r = JSON.parse(readFileSync(this.d.rulesFile, 'utf8')) as SecurityRules
        if (r.version && Array.isArray(r.rules) && r.rules.length >= 5 && cmpVersion(r.version, BUNDLED_RULES.version) > 0) { this.source = 'aktualisiert'; return r }
      }
    } catch { /* eingebaute Regeln */ }
    this.source = 'eingebaut'; return BUNDLED_RULES
  }
  rulesInfo(): SecurityRulesInfo { return { version: this.rules.version, date: this.rules.date, count: this.rules.rules.length, source: this.source } }
  async updateRules(fetchImpl: FetchLike = this.d.fetchImpl ?? fetch, url = RULES_URL): Promise<{ updated: boolean; info: SecurityRulesInfo }> {
    assertAllowedUrl(url)
    const res = await fetchImpl(url, { headers: { 'user-agent': 'TRM-Craft' } })
    if (!res.ok) throw new Error(`Die Sicherheitsregeln konnten nicht geladen werden (${res.status}).`)
    const r = (await res.json()) as SecurityRules
    const valid = r && typeof r.version === 'string' && Array.isArray(r.rules) && r.rules.length >= 5 && r.rules.every((x) => x.id && x.title && typeof x.weight === 'number' && [...(x.anyOf ?? []), ...(x.allOf ?? []).flat()].every((s) => typeof s === 'string') && (!x.regex || (() => { try { new RegExp(x.regex); return !/\([^)]*[+*]\)[+*]/.test(x.regex) } catch { return false } })()))
    if (!valid) throw new Error('Die heruntergeladenen Sicherheitsregeln sind ungültig und wurden verworfen.')
    if (cmpVersion(r.version, this.rules.version) <= 0) return { updated: false, info: this.rulesInfo() }
    if (this.d.rulesFile) { mkdirSync(dirname(this.d.rulesFile), { recursive: true }); writeFileSync(this.d.rulesFile, JSON.stringify(r)) }
    this.rules = r; this.source = 'aktualisiert'; return { updated: true, info: this.rulesInfo() }
  }

  /** Prüft Dateien (volle Pfade). Gibt je Datei ein Urteil zurück. */
  async check(paths: string[], opt: { allowed?: Set<string> } = {}): Promise<ModVerdict[]> {
    const items = paths.map((p) => { const buf = readFileSync(p); return { p, buf, sha1: createHash('sha1').update(buf).digest('hex') } })
    const origins = await lookupOrigins(items, this.d)
    const out: ModVerdict[] = []
    for (const it of items) {
      const origin = origins.get(it.sha1) ?? { kind: 'unbekannt' as const }
      let findings: SecurityFinding[] = []; let summary = ''; let verdict: SecurityVerdict
      try { findings = applyRules(await readJar(it.p), this.rules.rules); ({ verdict, summary } = decide(findings, origin)) }
      catch { verdict = 'yellow'; summary = 'Die Datei ist keine gültige JAR/ZIP-Datei oder beschädigt. Der Server kann sie nicht laden. Lade sie neu herunter.'; findings = [{ id: 'corrupt', title: 'Beschädigte oder keine JAR-Datei', detail: summary, weight: 5 }] }
      const allowed = opt.allowed?.has(it.sha1)
      const v: ModVerdict = { file: basename(it.p), sha1: it.sha1, verdict: allowed && verdict === 'red' ? 'yellow' : verdict, origin, findings, summary: allowed && verdict === 'red' ? `Von dir freigegeben. ${summary}` : summary, scannedAt: Date.now(), allowed: allowed || undefined }
      if (this.d.defender && this.d.platform !== 'linux') v.defender = await defenderScan(it.p)
      if (v.defender === 'bedroht' && !allowed) { v.verdict = 'red'; v.summary = `Windows Defender meldet eine Bedrohung. ${v.summary}` }
      out.push(v)
    }
    return out
  }
}

// ---------- Quarantäne ----------
export const quarantineDir = (serverDir: string) => join(serverDir, '.trm', 'quarantine')
export function quarantineFile(serverDir: string, from: string): string {
  const to = join(quarantineDir(serverDir), basename(from))
  mkdirSync(dirname(to), { recursive: true }); renameSync(from, to); return to
}
export function listQuarantine(serverDir: string): string[] { try { return readdirSync(quarantineDir(serverDir)).filter((f) => statSync(join(quarantineDir(serverDir), f)).isFile()) } catch { return [] } }
export function releaseFile(serverDir: string, file: string, backTo: string): string {
  const from = join(quarantineDir(serverDir), basename(file))
  if (!existsSync(from)) throw new Error('Die Datei liegt nicht in der Quarantäne.')
  mkdirSync(backTo, { recursive: true }); const to = join(backTo, basename(file)); renameSync(from, to); return to
}
