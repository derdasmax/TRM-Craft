import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'

export interface CrashReport { when: string; version: string; platform: string; kind: string; text: string }

/** Entfernt persönliche Pfade, IPs und Zugangsdaten, bevor ein Bericht gezeigt oder kopiert wird. */
export function redact(text: string, home: string, user: string): string {
  let t = text
  if (home) t = t.split(home).join('~')
  if (user && user.length > 2) t = t.replace(new RegExp(`(?<=[\\\\/])${user.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}(?=[\\\\/])`, 'g'), '<Benutzer>')
  return t
    .replace(/\b\d{1,3}(?:\.\d{1,3}){3}\b/g, '<IP>')
    .replace(/(token|secret|password|passwort|key)(["'\s:=]+)[^\s"',;]{6,}/gi, '$1$2<entfernt>')
    .slice(0, 12_000)
}

export function saveCrash(file: string, r: CrashReport): void {
  try { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, JSON.stringify(r)) } catch { /* der Absturzmelder darf nie selbst abstürzen */ }
}
export function loadCrash(file: string): CrashReport | null {
  try { if (!existsSync(file)) return null; const r = JSON.parse(readFileSync(file, 'utf8')) as CrashReport; return typeof r.text === 'string' ? r : null } catch { return null }
}
export function clearCrash(file: string): void { try { rmSync(file, { force: true }) } catch { /* ignorieren */ } }
export const crashFile = (dataDir: string) => join(dataDir, 'crash-pending.json')
