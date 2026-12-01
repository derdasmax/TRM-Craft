import { appendFileSync, mkdirSync, renameSync, statSync } from 'node:fs'
import { dirname } from 'node:path'

export type AuditKind = 'login' | 'login-failed' | 'locked' | 'logout' | 'upload' | 'download' | 'delete' | 'rename' | 'mkdir' | 'rmdir' | 'setstat' | 'denied'
export interface AuditEntry { ts: string; kind: AuditKind; user: string; ip: string; serverId?: string; path?: string; bytes?: number; detail?: string }

/** Verlauf aller Anmeldungen und Dateiänderungen: im Speicher (letzte 500) und als JSON-Zeilen in einer Datei. */
export class AuditLog {
  private ring: AuditEntry[] = []
  constructor(private readonly file: string | null, private readonly onEntry?: (e: AuditEntry) => void) {}

  record(e: Omit<AuditEntry, 'ts'>): void {
    const entry: AuditEntry = { ts: new Date().toISOString(), ...e }
    this.ring.push(entry)
    if (this.ring.length > 500) this.ring.shift()
    try {
      if (this.file) {
        mkdirSync(dirname(this.file), { recursive: true })
        try { if (statSync(this.file).size > 2_000_000) renameSync(this.file, `${this.file}.1`) } catch { /* noch keine Datei */ }
        appendFileSync(this.file, JSON.stringify(entry) + '\n')
      }
    } catch { /* Protokollieren darf den Betrieb nie stören */ }
    try { this.onEntry?.(entry) } catch { /* ignorieren */ }
  }

  recent(limit = 200): AuditEntry[] { return this.ring.slice(-limit).reverse() }
}
