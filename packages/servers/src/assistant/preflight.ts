import { statfsSync } from 'node:fs'
import type { PreflightWarning } from '@trm/core'

export interface PreflightInput {
  running: boolean
  ramMb: number
  totalMb: number
  freeMb: number
  eulaAccepted: boolean
  proxy: boolean
  portFree: boolean
  port: number
  dir: string
  /** Nur für Tests. */
  freeDiskGb?: number
}

/** Vorbeugend: Was könnte den Start verhindern? Gibt Warnungen mit Lösungsvorschlag zurück. */
export function preflight(i: PreflightInput): PreflightWarning[] {
  const w: PreflightWarning[] = []
  if (!i.proxy && !i.eulaAccepted) w.push({ id: 'eula', severity: 'error', title: 'EULA nicht akzeptiert', detail: 'Minecraft startet erst, wenn du den Nutzungsbedingungen zustimmst.', fix: { kind: 'eula', label: 'EULA lesen' } })
  if (!i.running && !i.portFree) w.push({ id: 'port', severity: 'error', title: `Port ${i.port} ist belegt`, detail: 'Ein anderes Programm oder ein zweiter Server nutzt den Port.', fix: { kind: 'change-port', label: 'Freien Port wählen' } })
  if (!i.running && i.ramMb > i.totalMb * 0.8) w.push({ id: 'ram-high', severity: 'warn', title: 'RAM-Zuteilung ist sehr hoch', detail: `${(i.ramMb / 1024).toFixed(1)} GB von ${(i.totalMb / 1024).toFixed(1)} GB: Windows und andere Programme bekommen zu wenig.`, fix: { kind: 'lower-ram', label: 'RAM senken' } })
  if (!i.running && i.ramMb > i.freeMb) w.push({ id: 'ram-free', severity: 'warn', title: 'Gerade nicht genug freier RAM', detail: `Frei sind ${(i.freeMb / 1024).toFixed(1)} GB, der Server will ${(i.ramMb / 1024).toFixed(1)} GB. Schließe andere Programme.`, fix: { kind: 'lower-ram', label: 'RAM senken' } })
  let free = i.freeDiskGb
  if (free === undefined) { try { const s = statfsSync(i.dir); free = (s.bavail * s.bsize) / 1073741824 } catch { free = undefined } }
  if (free !== undefined && free < 5) w.push({ id: 'disk', severity: free < 1 ? 'error' : 'warn', title: 'Wenig Speicherplatz', detail: `Nur noch ${free.toFixed(1)} GB frei. Welten können nicht gespeichert werden, wenn es voll ist.`, fix: { kind: 'open-cleaner', label: 'Speicher-Aufräumer öffnen' } })
  return w
}
