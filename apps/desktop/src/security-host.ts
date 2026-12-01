import { existsSync, mkdirSync, readdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import type { ModVerdict, Settings } from '@trm/core'
import { listQuarantine, quarantineDir, quarantineFile, releaseFile, sha1File, type SecurityService, type ServerManager } from '@trm/servers'

interface Saved { allowed: string[]; verdicts: ModVerdict[] }

/** Verbindet den Sicherheitscheck mit den Server-Ordnern: prüft, merkt sich Ergebnisse, verschiebt Gefährliches in die Quarantäne. */
export class SecurityHost {
  private busy = new Map<string, Promise<ModVerdict[]>>()
  constructor(private readonly d: { service: SecurityService; servers: ServerManager; settings: () => Settings; notify: (title: string, body: string) => void }) {}

  private file(id: string) { return join(this.d.servers.serverDir(id), '.trm', 'security.json') }
  private load(id: string): Saved { try { return JSON.parse(readFileSync(this.file(id), 'utf8')) as Saved } catch { return { allowed: [], verdicts: [] } } }
  private save(id: string, s: Saved) { const f = this.file(id); mkdirSync(dirname(f), { recursive: true }); const t = `${f}.tmp`; writeFileSync(t, JSON.stringify(s)); renameSync(t, f) }
  private folders(id: string) { return ['mods', 'plugins'].map((x) => join(this.d.servers.serverDir(id), x)) }

  /** Gespeicherte Ergebnisse plus alles, was in der Quarantäne liegt. */
  list(id: string): ModVerdict[] {
    const s = this.load(id); const q = new Set(listQuarantine(this.d.servers.serverDir(id)))
    const out = s.verdicts.filter((v) => !q.has(v.file) || v.quarantined).map((v) => ({ ...v, quarantined: q.has(v.file) || undefined }))
    for (const f of q) if (!out.some((v) => v.file === f)) out.push({ file: f, sha1: '', verdict: 'red', origin: { kind: 'unbekannt' }, findings: [], summary: 'In der Quarantäne.', scannedAt: 0, quarantined: true })
    return out
  }

  /** Prüft alle Mods und Plugins eines Servers (oder nur `only`). Rote Dateien kommen in die Quarantäne, wenn gewünscht. */
  scan(id: string, only?: string[]): Promise<ModVerdict[]> {
    const running = this.busy.get(id); if (running && !only) return running
    const p = (async () => {
      const saved = this.load(id)
      const files = this.folders(id).flatMap((dir) => (existsSync(dir) ? readdirSync(dir).filter((f) => /\.jar$/i.test(f) && (!only || only.includes(f))).map((f) => join(dir, f)) : []))
      const verdicts = files.length ? await this.d.service.check(files, { allowed: new Set(saved.allowed) }) : []
      const sd = this.d.servers.serverDir(id)
      if (this.d.settings().security.autoQuarantine) {
        for (const v of verdicts) {
          if (v.verdict !== 'red') continue
          const path = files.find((f) => f.endsWith(v.file))
          if (!path) continue
          try { quarantineFile(sd, path); v.quarantined = true; this.d.servers.feedProblems(id, [`[TRM-Craft] Sicherheit: „${v.file}“ ist gefährlich und wurde in die Quarantäne verschoben.`]); this.d.notify('Gefährliche Datei gefunden', `„${v.file}“ wurde in die Quarantäne verschoben und wird nicht geladen.`) } catch { /* in Benutzung */ }
        }
      }
      const keep = saved.verdicts.filter((o) => (only ? !only.includes(o.file) : false) && !verdicts.some((v) => v.file === o.file))
      saved.verdicts = [...keep.filter((k) => k.quarantined), ...verdicts, ...(only ? keep.filter((k) => !k.quarantined) : [])]
      this.save(id, saved)
      return this.list(id)
    })().finally(() => this.busy.delete(id))
    if (!only) this.busy.set(id, p)
    return p
  }

  /** Vor dem Start: Neue oder geänderte Dateien kurz prüfen, damit nichts Rotes mitstartet. */
  async guardStart(id: string): Promise<void> {
    const saved = this.load(id)
    const known = new Set(saved.verdicts.map((v) => v.sha1))
    const fresh = this.folders(id).flatMap((dir) => (existsSync(dir) ? readdirSync(dir).filter((f) => /\.jar$/i.test(f)).filter((f) => { try { return !known.has(sha1File(join(dir, f))) } catch { return false } }) : []))
    if (fresh.length) await this.scan(id, fresh)
  }

  /** Du gibst eine Datei ausdrücklich frei: Sie geht zurück in den Ordner und wird nicht wieder rot gemeldet. */
  release(id: string, file: string): void {
    const sd = this.d.servers.serverDir(id)
    const qpath = join(quarantineDir(sd), file)
    const hash = existsSync(qpath) ? sha1File(qpath) : undefined
    const rec = this.d.servers.recordOf(id)
    const back = join(sd, (['paper', 'purpur', 'folia', 'spigot', 'velocity', 'waterfall', 'bungeecord'].includes(rec.loader) ? 'plugins' : 'mods'))
    releaseFile(sd, file, back)
    const s = this.load(id); if (hash && !s.allowed.includes(hash)) s.allowed.push(hash)
    s.verdicts = s.verdicts.map((v) => (v.file === file ? { ...v, quarantined: undefined, allowed: true, verdict: 'yellow' as const, summary: `Von dir freigegeben. ${v.summary}` } : v))
    this.save(id, s)
  }
}
