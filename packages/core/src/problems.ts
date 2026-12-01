/** Typen des Error-Assistenten (Hauptprozess und Oberfläche). */
export type FixKind =
  | 'install-java' | 'reinstall-java' | 'disable-mod' | 'install-dependency' | 'change-port' | 'raise-ram' | 'lower-ram' | 'reset-jvm'
  | 'firewall' | 'remove-lock' | 'eula' | 'set-property' | 'restart' | 'mod-doctor' | 'report'
  // Navigation: öffnet die passende Seite der App
  | 'open-software' | 'open-backups' | 'open-properties' | 'open-files' | 'open-players' | 'open-network' | 'open-performance' | 'open-updates'
  | 'open-security' | 'open-cleaner' | 'open-logs' | 'open-sftp' | 'run-diagnose' | 'check-updates' | 'none'

export interface ProblemFix { kind: FixKind; label: string; args?: Record<string, string> }
export type ProblemStatus = 'open' | 'fixed' | 'ignored'
export type ProblemSeverity = 'info' | 'warn' | 'error' | 'critical'
export type ProblemCategory = 'java' | 'net' | 'mods' | 'plugins' | 'world' | 'start' | 'player' | 'app'

export interface Problem {
  /** Eindeutig je Server: Fehlertyp plus wichtigster Parameter (z. B. Modname). */
  key: string
  serverId: string
  defId: string
  category: ProblemCategory
  title: string
  severity: ProblemSeverity
  /** Texte sind schon mit den erkannten Werten ausgefüllt. */
  explain: string
  cause: string
  steps: string[]
  fix?: ProblemFix
  params: Record<string, string>
  /** Die Logzeilen, an denen der Fehler erkannt wurde (mit Zeilennummer im durchsuchten Ausschnitt). */
  evidence: { line: number; text: string }[]
  firstSeen: number
  lastSeen: number
  count: number
  status: ProblemStatus
}

export interface ProblemDbInfo { version: string; date: string; count: number; source: 'eingebaut' | 'aktualisiert' }

export interface DoctorState {
  serverId: string
  phase: 'idle' | 'backup' | 'testing' | 'done' | 'failed' | 'cancelled'
  /** Mods, die noch verdächtig sind. */
  suspects: string[]
  step: number
  /** Gefundene Ursache. */
  culprit?: string
  message: string
}

export interface PreflightWarning { id: string; severity: ProblemSeverity; title: string; detail: string; fix?: ProblemFix }
