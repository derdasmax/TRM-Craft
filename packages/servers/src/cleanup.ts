import { createHash } from 'node:crypto'
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, statSync, statfsSync, writeFileSync } from 'node:fs'
import { basename, dirname, join, resolve, sep } from 'node:path'
import type { BreakdownEntry, CleanItem, StorageReport, TrashEntry } from '@trm/core'
export type { BreakdownEntry, CleanItem, CleanKind, StorageReport, TrashEntry } from '@trm/core'


export interface CleanupServer { id: string; name: string; dir: string; backupDir: string; keep: number; running: boolean; javaMajor?: number }
export interface CleanupInput {
  dataDir: string
  runtimesDir: string
  serversDir: string
  servers: CleanupServer[]
  /** Logs und Crash-Reports, die älter sind, gelten als aufräumbar. */
  maxAgeDays?: number
  now?: number
}

const DAY = 86_400_000
const LABEL: Record<BreakdownEntry['key'], string> = { worlds: 'Welten', backups: 'Backups', server: 'Server-Dateien', java: 'Java-Versionen', logs: 'Logs', crash: 'Crash-Reports', cache: 'Cache und Downloads', tiles: 'Karten-Kacheln', trash: 'Papierkorb' }
const id = (kind: string, path: string) => createHash('sha1').update(`${kind}|${path}`).digest('hex').slice(0, 16)

/** Größe einer Datei oder eines Ordners (ohne Symlinks zu folgen). */
export function sizeOf(path: string): number {
  let st; try { st = statSync(path, { throwIfNoEntry: false }) } catch { return 0 }
  if (!st) return 0
  if (!st.isDirectory()) return st.size
  let total = 0
  const stack = [path]
  while (stack.length) {
    const d = stack.pop()!
    let entries; try { entries = readdirSync(d, { withFileTypes: true }) } catch { continue }
    for (const e of entries) {
      const p = join(d, e.name)
      if (e.isSymbolicLink()) continue
      if (e.isDirectory()) stack.push(p)
      else { try { total += statSync(p).size } catch { /* verschwunden */ } }
    }
  }
  return total
}

const list = (dir: string) => { try { return readdirSync(dir, { withFileTypes: true }) } catch { return [] } }
const mtime = (p: string) => { try { return statSync(p).mtimeMs } catch { return 0 } }
const isWorld = (dir: string) => existsSync(join(dir, 'level.dat')) || existsSync(join(dir, 'region'))

/** Sucht aufräumbare Dinge und misst, wofür der Speicher draufgeht. Löscht nichts. */
export function scanStorage(i: CleanupInput): StorageReport {
  const now = i.now ?? Date.now()
  const maxAge = (i.maxAgeDays ?? 14) * DAY
  const items: CleanItem[] = []
  const add = (it: Omit<CleanItem, 'id'>) => { if (it.bytes >= 0) items.push({ ...it, id: id(it.kind, it.path) }) }
  const bd: Record<BreakdownEntry['key'], number> = { worlds: 0, backups: 0, server: 0, java: 0, logs: 0, crash: 0, cache: 0, tiles: 0, trash: sizeOf(join(i.dataDir, 'trash')) }
  const known = new Set(i.servers.map((s) => resolve(s.dir)))
  const usedJava = new Set(i.servers.map((s) => s.javaMajor).filter((x): x is number => !!x))

  for (const s of i.servers) {
    const total = sizeOf(s.dir)
    let worlds = 0, logs = 0, crash = 0, cache = 0, tiles = 0
    for (const e of list(s.dir)) {
      const p = join(s.dir, e.name)
      if (e.isDirectory() && isWorld(p)) worlds += sizeOf(p)
      else if (e.isDirectory() && e.name === 'logs') {
        logs += sizeOf(p)
        if (!s.running) for (const f of list(p)) { const fp = join(p, f.name); if (f.isFile() && f.name !== 'latest.log' && now - mtime(fp) > maxAge) add({ kind: 'old-log', label: `Altes Log „${f.name}“`, detail: s.name, path: fp, bytes: sizeOf(fp), serverId: s.id }) }
      } else if (e.isDirectory() && e.name === 'crash-reports') {
        crash += sizeOf(p)
        if (!s.running) for (const f of list(p)) { const fp = join(p, f.name); if (f.isFile() && now - mtime(fp) > maxAge) add({ kind: 'crash-report', label: `Crash-Report „${f.name}“`, detail: s.name, path: fp, bytes: sizeOf(fp), serverId: s.id }) }
      } else if (e.isFile() && /^hs_err_pid\d+\.log$/.test(e.name)) {
        crash += sizeOf(p)
        if (!s.running && now - mtime(p) > maxAge) add({ kind: 'crash-report', label: `Java-Absturzdatei „${e.name}“`, detail: s.name, path: p, bytes: sizeOf(p), serverId: s.id })
      } else if (e.isDirectory() && (e.name === 'restore-tmp' || e.name.startsWith('.trm-sw-')) || (e.isFile() && e.name.endsWith('.part'))) {
        const b = sizeOf(p); cache += b
        if (!s.running) add({ kind: 'cache', label: e.isFile() ? `Abgebrochener Download „${e.name}“` : `Temporärer Ordner „${e.name}“`, detail: s.name, path: p, bytes: b, serverId: s.id })
      }
    }
    // Karten-Kacheln von Welten, die es nicht mehr gibt
    const mapDir = join(s.dir, '.trm', 'map')
    for (const e of list(mapDir)) {
      if (!e.isDirectory()) continue
      const p = join(mapDir, e.name); const b = sizeOf(p); tiles += b
      const worldName = e.name.replace(/__.*$/, '')
      if (!s.running && !isWorld(join(s.dir, worldName))) add({ kind: 'tiles', label: `Karten-Kacheln der gelöschten Welt „${worldName}“`, detail: s.name, path: p, bytes: b, serverId: s.id })
    }
    // doppelte Mod-Dateien (gleicher Inhalt): die jüngste bleibt
    if (!s.running) for (const folder of ['mods', 'plugins']) {
      const files = list(join(s.dir, folder)).filter((f) => f.isFile() && /\.jar(\.disabled)?$/i.test(f.name)).map((f) => join(s.dir, folder, f.name))
      const bySize = new Map<number, string[]>()
      for (const f of files) { const z = sizeOf(f); bySize.set(z, [...(bySize.get(z) ?? []), f]) }
      for (const group of bySize.values()) {
        if (group.length < 2) continue
        const byHash = new Map<string, string[]>()
        for (const f of group) { const h = createHash('sha1').update(readFileSync(f)).digest('hex'); byHash.set(h, [...(byHash.get(h) ?? []), f]) }
        for (const same of byHash.values()) if (same.length > 1) for (const dup of same.sort((a, b) => mtime(b) - mtime(a)).slice(1)) add({ kind: 'duplicate-mod', label: `Doppelte Datei „${basename(dup)}“`, detail: s.name, path: dup, bytes: sizeOf(dup), serverId: s.id })
      }
    }
    bd.worlds += worlds; bd.logs += logs; bd.crash += crash; bd.cache += cache; bd.tiles += tiles
    bd.server += Math.max(0, total - worlds - logs - crash - cache - tiles)

    // Backups: alles über der Aufbewahrungsregel, das neueste bleibt immer
    const backups = list(s.backupDir).filter((f) => f.isFile()).map((f) => ({ p: join(s.backupDir, f.name), t: mtime(join(s.backupDir, f.name)) })).sort((a, b) => b.t - a.t)
    bd.backups += backups.reduce((n, b) => n + sizeOf(b.p), 0)
    for (const b of backups.slice(Math.max(1, s.keep))) add({ kind: 'old-backup', label: `Altes Backup „${basename(b.p)}“`, detail: `${s.name} (Regel: ${s.keep} behalten)`, path: b.p, bytes: sizeOf(b.p), serverId: s.id })
  }

  // Ordner gelöschter Server
  for (const e of list(i.serversDir)) {
    const p = resolve(i.serversDir, e.name)
    if (!e.isDirectory() || known.has(p)) continue
    const b = sizeOf(p); bd.server += b
    add({ kind: 'orphan-server', label: `Ordner eines gelöschten Servers „${e.name}“`, detail: 'Kann Welten enthalten', path: p, bytes: b, risky: true })
  }
  // Java-Versionen, die kein Server mehr braucht
  for (const e of list(i.runtimesDir)) {
    const p = join(i.runtimesDir, e.name); const b = sizeOf(p)
    const m = /^java-(\d+)$/.exec(e.name)
    if (m) { bd.java += b; if (!usedJava.has(Number(m[1]))) add({ kind: 'unused-java', label: `Java ${m[1]}`, detail: 'Kein Server nutzt diese Version', path: p, bytes: b }) }
    else if (e.name.endsWith('.part') || e.name.endsWith('.download') || e.name.startsWith('.trm-')) { bd.cache += b; add({ kind: 'cache', label: `Rest eines Java-Downloads „${e.name}“`, detail: '', path: p, bytes: b }) }
  }
  // Logs der App und Download-Cache
  const appLogs = join(i.dataDir, 'logs')
  for (const f of list(appLogs)) { const fp = join(appLogs, f.name); const b = sizeOf(fp); bd.logs += b; if (f.isFile() && /\.\d+\.log$/.test(f.name) && now - mtime(fp) > maxAge) add({ kind: 'old-log', label: `Altes App-Log „${f.name}“`, detail: 'TRM-Craft', path: fp, bytes: b }) }
  for (const name of ['cache', 'tmp', 'downloads']) { const p = join(i.dataDir, name); if (existsSync(p)) { const b = sizeOf(p); bd.cache += b; if (b > 0) add({ kind: 'cache', label: `Zwischenspeicher „${name}“`, detail: '', path: p, bytes: b }) } }
  bd.backups += list(join(i.dataDir, 'backups')).reduce((n, e) => (i.servers.some((s) => resolve(s.backupDir) === resolve(i.dataDir, 'backups', e.name)) ? n : n + sizeOf(join(i.dataDir, 'backups', e.name))), 0)

  let freeGb: number | null = null, totalGb: number | null = null
  try { const f = statfsSync(i.dataDir); freeGb = (f.bavail * f.bsize) / 1073741824; totalGb = (f.blocks * f.bsize) / 1073741824 } catch { /* unbekannt */ }
  const breakdown = (Object.keys(bd) as BreakdownEntry['key'][]).map((key) => ({ key, label: LABEL[key], bytes: bd[key] })).filter((b) => b.bytes > 0).sort((a, b) => b.bytes - a.bytes)
  return { breakdown, items: items.sort((a, b) => b.bytes - a.bytes), reclaimable: items.filter((x) => !x.risky).reduce((n, x) => n + x.bytes, 0), freeGb, totalGb }
}

// ---------- Papierkorb ----------
const manifestFile = (dataDir: string) => join(dataDir, 'trash', 'manifest.json')
export function trashList(dataDir: string): TrashEntry[] { try { return (JSON.parse(readFileSync(manifestFile(dataDir), 'utf8')) as { entries: TrashEntry[] }).entries } catch { return [] } }
const saveTrash = (dataDir: string, entries: TrashEntry[]) => { mkdirSync(join(dataDir, 'trash'), { recursive: true }); writeFileSync(manifestFile(dataDir), JSON.stringify({ entries })) }

function moveAway(from: string, to: string) {
  mkdirSync(dirname(to), { recursive: true })
  try { renameSync(from, to) } catch { cpSync(from, to, { recursive: true }); rmSync(from, { recursive: true, force: true }) }
}

/**
 * Räumt die gewählten Einträge auf, indem sie in den Papierkorb der App wandern (7 Tage wiederherstellbar).
 * Es zählt nur, was ein frischer Scan selbst gefunden hat: Eine manipulierte Liste kann nichts anderes löschen.
 * Geschützt bleibt immer: aktive Welten, laufende Server und das jeweils neueste Backup (der Scan schlägt sie gar nicht erst vor).
 */
export function applyCleanup(i: CleanupInput, ids: string[], now = Date.now()): { removed: number; bytes: number; skipped: string[] } {
  const scan = scanStorage({ ...i, now })
  const byId = new Map(scan.items.map((x) => [x.id, x]))
  const entries = trashList(i.dataDir)
  let removed = 0, bytes = 0; const skipped: string[] = []
  const roots = [i.dataDir, i.runtimesDir, ...i.servers.map((s) => s.backupDir)].map((r) => resolve(r))
  for (const want of ids) {
    const it = byId.get(want)
    if (!it) { skipped.push(want); continue }
    const p = resolve(it.path)
    if (!roots.some((r) => p === r || p.startsWith(r + sep)) || !existsSync(p)) { skipped.push(want); continue }
    const stored = join(i.dataDir, 'trash', `${now}-${it.id}`, basename(p))
    try { moveAway(p, stored); entries.push({ id: `${now}-${it.id}`, label: it.label, original: p, stored, bytes: it.bytes, deletedAt: now }); removed++; bytes += it.bytes } catch { skipped.push(want) }
  }
  saveTrash(i.dataDir, entries)
  return { removed, bytes, skipped }
}

/** Stellt etwas aus dem Papierkorb wieder her (an den alten Ort, nur wenn dort nichts liegt). */
export function restoreFromTrash(dataDir: string, entryId: string): boolean {
  const entries = trashList(dataDir); const e = entries.find((x) => x.id === entryId)
  if (!e || !existsSync(e.stored) || existsSync(e.original)) return false
  moveAway(e.stored, e.original); rmSync(dirname(e.stored), { recursive: true, force: true })
  saveTrash(dataDir, entries.filter((x) => x.id !== entryId)); return true
}

/** Löscht Papierkorb-Einträge endgültig, die älter als `days` Tage sind. */
export function emptyTrash(dataDir: string, days = 7, now = Date.now()): number {
  const entries = trashList(dataDir); let n = 0
  const keep = entries.filter((e) => { if (now - e.deletedAt < days * DAY) return true; rmSync(dirname(e.stored), { recursive: true, force: true }); n++; return false })
  saveTrash(dataDir, keep); return n
}
