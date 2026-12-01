import { existsSync, mkdirSync, readdirSync, readFileSync, renameSync, statSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import type { Problem, ProblemDbInfo, ProblemStatus } from '@trm/core'
import { assertAllowedUrl, type FetchLike } from '../download'
import { BUILTIN_DB, ErrorDetector, parseErrorDb, type ErrorDb } from './engine'

export const DB_URL = 'https://raw.githubusercontent.com/derdasmax/TRM-Craft/main/packages/servers/errors/db.json'
const MAX_KEEP = 200

const newer = (a: string, b: string) => {
  const pa = a.split('.').map((x) => parseInt(x, 10) || 0), pb = b.split('.').map((x) => parseInt(x, 10) || 0)
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) { const d = (pa[i] ?? 0) - (pb[i] ?? 0); if (d) return d > 0 }
  return false
}

export interface ProblemServiceDeps {
  /** Ordner für gespeicherte Probleme je Bereich: Server-ID oder `_app`. */
  fileFor: (scope: string) => string
  /** Datei mit einer aktualisierten Fehlerdatenbank (optional, überschreibt die eingebaute, wenn neuer). */
  dbFile: string
  emitChanged: (scope: string) => void
  emitNew: (p: Problem) => void
  now?: () => number
}

/**
 * Erkennt Fehler in Logzeilen, merkt sie sich je Server (offen / behoben / ignoriert) und meldet neue.
 * Ein gleicher Fehler wird nicht doppelt gemeldet; kommt er nach „behoben“ wieder, wird er erneut geöffnet.
 */
export class ProblemService {
  private detector: ErrorDetector
  private source: ProblemDbInfo['source'] = 'eingebaut'
  private cache = new Map<string, Problem[]>()
  constructor(private readonly d: ProblemServiceDeps) {
    this.detector = new ErrorDetector(this.loadDb())
  }

  private loadDb(): ErrorDb {
    try {
      if (existsSync(this.d.dbFile)) {
        const db = parseErrorDb(JSON.parse(readFileSync(this.d.dbFile, 'utf8')))
        if (db && newer(db.version, BUILTIN_DB.version)) { this.source = 'aktualisiert'; return db }
      }
    } catch { /* kaputte Datei: eingebaute Datenbank */ }
    this.source = 'eingebaut'
    return BUILTIN_DB
  }

  dbInfo(): ProblemDbInfo { return { version: this.detector.db.version, date: this.detector.db.date, count: this.detector.db.entries.length, source: this.source } }

  /** Lädt eine neuere Fehlerdatenbank (ohne App-Update). Gibt die Info und ob es neuer war zurück. */
  async updateDb(fetchImpl: FetchLike = fetch, url = DB_URL): Promise<{ updated: boolean; info: ProblemDbInfo }> {
    assertAllowedUrl(url)
    const res = await fetchImpl(url, { headers: { 'user-agent': 'TRM-Craft' } })
    if (!res.ok) throw new Error(`Die Fehlerdatenbank konnte nicht geladen werden (${res.status}).`)
    const db = parseErrorDb(await res.json())
    if (!db) throw new Error('Die heruntergeladene Fehlerdatenbank ist ungültig und wurde verworfen.')
    if (!newer(db.version, this.detector.db.version)) return { updated: false, info: this.dbInfo() }
    mkdirSync(dirname(this.d.dbFile), { recursive: true })
    const tmp = `${this.d.dbFile}.tmp`
    writeFileSync(tmp, JSON.stringify(db)); renameSync(tmp, this.d.dbFile)
    this.detector = new ErrorDetector(db); this.source = 'aktualisiert'
    return { updated: true, info: this.dbInfo() }
  }

  private read(scope: string): Problem[] {
    const hit = this.cache.get(scope)
    if (hit) return hit
    let list: Problem[] = []
    try { const f = this.d.fileFor(scope); if (existsSync(f)) list = (JSON.parse(readFileSync(f, 'utf8')) as { problems?: Problem[] }).problems ?? [] } catch { list = [] }
    this.cache.set(scope, list)
    return list
  }

  private write(scope: string) {
    const list = this.read(scope)
    if (list.length > MAX_KEEP) list.splice(0, list.length - MAX_KEEP)
    try {
      const f = this.d.fileFor(scope)
      mkdirSync(dirname(f), { recursive: true })
      const tmp = `${f}.tmp`
      writeFileSync(tmp, JSON.stringify({ problems: list })); renameSync(tmp, f)
    } catch { /* Speichern darf den Betrieb nie stören */ }
  }

  list(scope: string): Problem[] { return [...this.read(scope)].sort((a, b) => Number(b.status === 'open') - Number(a.status === 'open') || b.lastSeen - a.lastSeen) }
  openCount(scope: string): number { return this.read(scope).filter((p) => p.status === 'open').length }
  get(scope: string, key: string): Problem | undefined { return this.read(scope).find((p) => p.key === key) }

  /** Durchsucht Zeilen. Gibt die neu entdeckten (oder wieder aufgetretenen) Probleme zurück. */
  feed(scope: string, lines: string[], from = 0): Problem[] {
    if (lines.length <= from) return []
    const list = this.read(scope)
    const now = (this.d.now ?? Date.now)()
    const fresh: Problem[] = []
    let changed = false
    for (const m of this.detector.detect(lines, from)) {
      const p = this.detector.toProblem(m, scope, now)
      const old = list.find((x) => x.key === p.key)
      if (!old) { list.push(p); fresh.push(p); changed = true; continue }
      // Dieselbe Meldung noch einmal im selben Ausschnitt: nur auffrischen, nicht erneut melden.
      if (old.status === 'ignored') continue
      if (old.status === 'fixed' && now - old.lastSeen > 3000) { Object.assign(old, p, { firstSeen: old.firstSeen, count: old.count + 1, status: 'open' as const }); fresh.push(old); changed = true; continue }
      if (now - old.lastSeen > 30_000) { old.count++; old.lastSeen = now; old.evidence = p.evidence; changed = true }
    }
    if (changed) { this.write(scope); this.d.emitChanged(scope); /* wichtigstes zuletzt: Die Karte in der Oberfläche zeigt das zuletzt gemeldete */ for (const p of [...fresh].reverse()) this.d.emitNew(p) }
    return fresh
  }

  setStatus(scope: string, key: string, status: ProblemStatus): boolean {
    const p = this.get(scope, key)
    if (!p) return false
    p.status = status; p.lastSeen = (this.d.now ?? Date.now)()
    this.write(scope); this.d.emitChanged(scope)
    return true
  }

  forget(scope: string): void { this.cache.delete(scope) }
}

/** Neueste Crash-Berichte und JVM-Absturzdateien eines Servers (nur solche, die nach `since` entstanden sind). */
export function readCrashFiles(dir: string, since: number, maxLines = 400): string[] {
  const out: string[] = []
  const take = (file: string) => {
    try { if (statSync(file).mtimeMs >= since - 2000) out.push(...readFileSync(file, 'utf8').split(/\r?\n/).slice(0, maxLines)) } catch { /* ignorieren */ }
  }
  try {
    const cr = join(dir, 'crash-reports')
    if (existsSync(cr)) {
      const files = readdirSync(cr).filter((f) => f.endsWith('.txt')).map((f) => join(cr, f)).sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)
      if (files[0]) take(files[0])
    }
    for (const f of readdirSync(dir)) if (/^hs_err_pid\d+\.log$/.test(f)) take(join(dir, f))
  } catch { /* ignorieren */ }
  return out
}
