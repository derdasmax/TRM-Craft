/** Mod- und Plugin-Sicherheitscheck (Hauptprozess und Oberfläche). */
export type SecurityVerdict = 'green' | 'yellow' | 'red'
export interface SecurityFinding { id: string; title: string; detail: string; weight: number; critical?: boolean; vuln?: boolean }
export interface SecurityOrigin { kind: 'modrinth' | 'curseforge' | 'unbekannt'; projectId?: string; version?: string }
export interface ModVerdict {
  file: string
  sha1: string
  verdict: SecurityVerdict
  origin: SecurityOrigin
  findings: SecurityFinding[]
  /** Verständliche Zusammenfassung auf Deutsch. */
  summary: string
  scannedAt: number
  quarantined?: boolean
  /** Von dir ausdrücklich freigegeben. */
  allowed?: boolean
  defender?: 'sauber' | 'bedroht' | 'nicht verfügbar'
}
export interface SecurityRulesInfo { version: string; date: string; count: number; source: 'eingebaut' | 'aktualisiert' }
