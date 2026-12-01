/** Speicher-Aufräumer (Hauptprozess und Oberfläche). */
export type CleanKind = 'old-backup' | 'unused-java' | 'old-log' | 'crash-report' | 'cache' | 'orphan-server' | 'tiles' | 'duplicate-mod'
export interface CleanItem { id: string; kind: CleanKind; label: string; detail: string; path: string; bytes: number; serverId?: string; /** Enthält womöglich wertvolle Daten: standardmäßig nicht angehakt. */ risky?: boolean }
export interface BreakdownEntry { key: 'worlds' | 'backups' | 'server' | 'java' | 'logs' | 'crash' | 'cache' | 'tiles' | 'trash'; label: string; bytes: number }
export interface StorageReport { breakdown: BreakdownEntry[]; items: CleanItem[]; reclaimable: number; freeGb: number | null; totalGb: number | null }
export interface TrashEntry { id: string; label: string; original: string; stored: string; bytes: number; deletedAt: number }
