export type UpdaterPhase =
  | 'idle'
  | 'checking'
  | 'uptodate'
  | 'available'
  | 'downloading'
  | 'ready'
  | 'countdown'
  | 'installing'
  | 'error'

export interface UpdaterState {
  phase: UpdaterPhase
  currentVersion: string
  version?: string
  /** Release-Notes als Markdown/Text (aus dem Changelog des GitHub-Releases). */
  notes?: string
  percent?: number
  bytesPerSecond?: number
  secondsLeft?: number
  error?: string
  lastChecked?: number
  /** Wurde zuletzt automatisch auf eine ältere Version zurückgesetzt? */
  rolledBackFrom?: string
}

/** Ein veröffentlichter Stand der App (GitHub-Release) für die Versions-Zeitleiste. */
export interface ReleaseInfo {
  version: string
  date: string
  notes: string
  prerelease: boolean
  /** Läuft gerade. */
  current: boolean
  /** Kann der Updater diese Version holen? Fehlt bei alten Programmversionen. */
  installable?: boolean
}
