import type { ProblemFix } from './problems'
/** Diagnose-Seite und Gesundheitsampel. */
export interface DiagCheck { id: string; group: 'system' | 'java' | 'netzwerk' | 'server'; label: string; status: 'ok' | 'warn' | 'fail'; detail: string; fix?: ProblemFix }
export interface HealthReason { level: 'ok' | 'warn' | 'fail'; text: string }
export interface Health { level: 'green' | 'yellow' | 'red' | 'grey'; label: string; reasons: HealthReason[] }
