import type { Health, HealthReason, Problem } from '@trm/core'

export interface HealthInput {
  running: boolean
  crashed: boolean
  tps?: number
  /** Genutzter RAM des Server-Prozesses in Prozent der Zuteilung. */
  ramPercent?: number
  problems: Pick<Problem, 'severity' | 'status' | 'title'>[]
  lastBackupAt: number | null
  backupsKeep: number
  now?: number
}

/** Gesundheitsampel eines Servers: grün, gelb, rot, mit verständlicher Begründung („Warum?“). */
export function computeHealth(i: HealthInput): Health {
  const now = i.now ?? Date.now()
  const reasons: HealthReason[] = []
  const add = (level: HealthReason['level'], text: string) => reasons.push({ level, text })
  if (i.crashed) add('fail', 'Der Server ist abgestürzt.')
  const open = i.problems.filter((p) => p.status === 'open')
  const bad = open.filter((p) => p.severity === 'critical' || p.severity === 'error')
  const warn = open.filter((p) => p.severity === 'warn')
  if (bad.length) add('fail', `${bad.length} Problem${bad.length > 1 ? 'e' : ''} offen: ${bad[0]!.title}${bad.length > 1 ? ' u. a.' : ''}`)
  else if (warn.length) add('warn', `${warn.length} Warnung${warn.length > 1 ? 'en' : ''} offen: ${warn[0]!.title}`)
  if (i.running && i.tps !== undefined) {
    if (i.tps < 12) add('fail', `Sehr niedrige TPS (${i.tps.toFixed(1)} von 20): Der Server ruckelt stark.`)
    else if (i.tps < 17) add('warn', `Die TPS sind etwas niedrig (${i.tps.toFixed(1)} von 20).`)
    else add('ok', `TPS gut (${i.tps.toFixed(1)}).`)
  }
  if (i.running && i.ramPercent !== undefined) {
    if (i.ramPercent >= 95) add('fail', `Der Arbeitsspeicher ist fast voll (${Math.round(i.ramPercent)} %).`)
    else if (i.ramPercent >= 85) add('warn', `Der Arbeitsspeicher ist ziemlich voll (${Math.round(i.ramPercent)} %).`)
    else add('ok', `Arbeitsspeicher in Ordnung (${Math.round(i.ramPercent)} %).`)
  }
  if (i.backupsKeep <= 0) add('warn', 'Backups sind ausgeschaltet.')
  else if (i.lastBackupAt === null) add('warn', 'Es gibt noch kein Backup.')
  else if (now - i.lastBackupAt > 7 * 86_400_000) add('warn', `Das letzte Backup ist ${Math.floor((now - i.lastBackupAt) / 86_400_000)} Tage alt.`)
  else add('ok', 'Es gibt ein aktuelles Backup.')
  if (!reasons.some((r) => r.level !== 'ok') && open.length === 0 && !i.running && !i.crashed) return { level: 'grey', label: 'Gestoppt', reasons: reasons.length ? reasons : [{ level: 'ok', text: 'Der Server ist gestoppt, nichts auffällig.' }] }
  const level = reasons.some((r) => r.level === 'fail') ? 'red' : reasons.some((r) => r.level === 'warn') ? 'yellow' : 'green'
  return { level, label: level === 'green' ? 'Gesund' : level === 'yellow' ? 'Beobachten' : 'Achtung', reasons }
}
