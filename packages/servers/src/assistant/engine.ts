import type { FixKind, Problem, ProblemCategory, ProblemFix, ProblemSeverity } from '@trm/core'
import builtin from '../../errors/db.json'
// eslint-disable-next-line no-control-regex
const ANSI = /\x1b\[[0-9;?]*[ -/]*[@-~]/g

export interface ErrorDef {
  id: string
  category: ProblemCategory
  title: string
  severity: ProblemSeverity
  patterns: string[]
  paramPatterns?: Record<string, string>
  explain: string
  cause: string
  steps: string[]
  fix?: { kind: FixKind; label: string; args?: Record<string, string> }
  /** Beispielzeilen, die genau diesen Fehler enthalten (Tests prüfen jede Datenbank-Zeile damit). */
  sample: string
}
export interface ErrorDb { version: string; date: string; entries: ErrorDef[] }

export const BUILTIN_DB = builtin as unknown as ErrorDb

const DEFAULTS: Record<string, string> = { mod: 'eine Mod', dep: 'die fehlende Abhängigkeit', plugin: 'ein Plugin', port: 'der Port', need: 'eine andere Version', have: 'die aktuelle Version', file: 'die Datei', arg: 'das Argument', ms: 'mehrere', code: 'ungleich 0', stage: 'dem Start' }
const fill = (text: string, params: Record<string, string>) => text.replace(/\{(\w+)\}/g, (_, k: string) => params[k] ?? DEFAULTS[k] ?? '?')
const baseName = (n: string) => n.replace(/\d+$/, '')
const RANK: Record<ProblemSeverity, number> = { critical: 0, error: 1, warn: 2, info: 3 }
// Allgemeine Treffer treten zurück, sobald ein genauerer Fehler gefunden wurde.
const GENERIC = new Set(['crash-generic', 'exit-code', 'connection-reset'])

export interface Match { def: ErrorDef; params: Record<string, string>; evidence: { line: number; text: string }[] }

/** Die Fehlerdatenbank: Muster werden einmal übersetzt, danach laufen beliebig viele Suchen. */
export class ErrorDetector {
  private compiled: { def: ErrorDef; rx: RegExp[]; prx: [string, RegExp][] }[]
  constructor(readonly db: ErrorDb = BUILTIN_DB) {
    this.compiled = db.entries.map((def) => ({
      def,
      rx: def.patterns.flatMap((p) => { try { return [new RegExp(p, 'i')] } catch { return [] } }),
      prx: Object.entries(def.paramPatterns ?? {}).flatMap(([k, p]) => { try { return [[k, new RegExp(p, 'i')] as [string, RegExp]] } catch { return [] } }),
    }))
  }

  /** Sucht Fehler in Logzeilen (neueste zuletzt). Zeilen vor `from` dienen nur als Zusammenhang für Werte (z. B. Modname), lösen aber selbst keinen Fund aus. */
  detect(lines: string[], from = 0): Match[] {
    const clean = lines.map((l) => l.replace(ANSI, ''))
    const text = clean.join('\n')
    const out: Match[] = []
    for (const { def, rx, prx } of this.compiled) {
      const evidence: Match['evidence'] = []
      const params: Record<string, string> = {}
      for (let i = from; i < clean.length; i++) {
        const line = clean[i]!
        for (const r of rx) {
          const m = r.exec(line)
          if (!m) continue
          if (evidence.length < 3) evidence.push({ line: i, text: line.slice(0, 400) })
          for (const [k, v] of Object.entries(m.groups ?? {})) if (v && !params[baseName(k)]) params[baseName(k)] = v.trim()
          break
        }
      }
      if (!evidence.length) continue
      for (const [k, r] of prx) { const m = r.exec(text); if (m?.[1] && !params[k]) params[k] = m[1].trim() }
      out.push({ def, params, evidence })
    }
    const specific = out.some((m) => !GENERIC.has(m.def.id))
    const hasCrash = out.some((m) => m.def.id === 'crash-generic')
    // Der Fehlercode allein sagt wenig: Gibt es einen Crash-Report oder eine genaue Ursache, tritt er zurück.
    return out.filter((m) => !(specific && GENERIC.has(m.def.id)) && !(hasCrash && m.def.id === 'exit-code')).sort((a, b) => RANK[a.def.severity] - RANK[b.def.severity])
  }

  /** Macht aus einem Treffer ein anzeigbares Problem (Texte mit den erkannten Werten ausgefüllt). */
  toProblem(m: Match, serverId: string, now = Date.now()): Problem {
    const p = m.params
    const key = `${m.def.id}|${p.mod ?? p.dep ?? p.plugin ?? p.port ?? p.file ?? ''}`.toLowerCase()
    const fix: ProblemFix | undefined = m.def.fix && { kind: m.def.fix.kind, label: fill(m.def.fix.label, p), args: { ...m.def.fix.args, ...p } }
    return {
      key, serverId, defId: m.def.id, category: m.def.category, title: m.def.title, severity: m.def.severity,
      explain: fill(m.def.explain, p), cause: fill(m.def.cause, p), steps: m.def.steps.map((s) => fill(s, p)),
      fix, params: p, evidence: m.evidence, firstSeen: now, lastSeen: now, count: 1, status: 'open',
    }
  }
}

/** Nimmt eine heruntergeladene Datenbank nur an, wenn sie vollständig und gültig ist. */
export function parseErrorDb(json: unknown): ErrorDb | null {
  const j = json as Partial<ErrorDb> | null
  if (!j || typeof j.version !== 'string' || !Array.isArray(j.entries) || j.entries.length < 10) return null
  const ok = j.entries.every((e) => e && typeof e.id === 'string' && typeof e.title === 'string' && Array.isArray(e.patterns) && e.patterns.every((p) => typeof p === 'string' && p.length < 600) && Array.isArray(e.steps))
  if (!ok) return null
  // Jedes Muster muss sich übersetzen lassen und darf nicht ewig laufen (kein verschachteltes „(a+)+“).
  for (const e of j.entries) for (const p of e.patterns) { try { new RegExp(p, 'i') } catch { return null }; if (/\([^)]*[+*]\)[+*]/.test(p)) return null }
  return { version: j.version, date: String(j.date ?? ''), entries: j.entries as ErrorDef[] }
}
