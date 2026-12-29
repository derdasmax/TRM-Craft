// Berechnet die nächste Version. Regeln:
//   letzte Stelle   jedes normale Release (Fehlerbehebungen, kleine Verbesserungen und Funktionen)
//   mittlere Stelle nur, wenn release.toml ein größeres Update nennt; die letzte Stelle beginnt dann wieder bei 0
//   erste Stelle    ebenso, und nur auf ausdrücklichen Wunsch
// chore/docs/test/ci/style/build allein lösen kein Release aus.

const RELEASE_TYPES = new Set(['feat', 'fix', 'perf', 'refactor'])
const HEADER = /^(\w+)(\([^)]*\))?(!)?:\s*(.+)$/

export function parseCommit(message) {
  const [subject = '', ...rest] = message.trim().split('\n')
  const m = HEADER.exec(subject.trim())
  const body = rest.join('\n')
  const breaking = !!(m && m[3]) || /BREAKING[ -]CHANGE/.test(body) || /\bBREAKING\b/.test(subject)
  if (!m) return { type: 'other', scope: null, subject: subject.trim(), breaking }
  return { type: m[1].toLowerCase(), scope: m[2] ? m[2].slice(1, -1) : null, subject: m[4].trim(), breaking }
}

/** Lohnt sich ein Release? Nur Doku, Tests oder Pipeline ändern nichts am Programm. */
export const worthRelease = (commits) => commits.some((c) => c.breaking || RELEASE_TYPES.has(c.type))

const parts = (v) => v.split('-')[0].split('.').map(Number)
export const compare = (a, b) => { const x = parts(a), y = parts(b); return x[0] - y[0] || x[1] - y[1] || x[2] - y[2] }

/** Eintrag `groesser = "2.3"` aus release.toml als volle Version, sonst null. */
export function markedVersion(toml) {
  const line = /^\s*groesser\s*=\s*(.*)$/m.exec(toml)
  if (!line) return null
  const v = /^"(\d+\.\d+)"\s*(#.*)?$/.exec(line[1])
  if (!v) throw new Error(`release.toml: groesser erwartet zum Beispiel "2.3", gefunden: ${line[1]}`)
  return `${v[1]}.0`
}

/**
 * Ohne Eintrag zählt immer nur die letzte Stelle hoch. Aus `feat:` oder `fix:` wird nichts mehr geraten.
 * @param lastStable  letzte stabile Version (z. B. "2.2.0"), oder null beim ersten Release
 * @param messages    Commit-Messages seit dem letzten stabilen Tag
 * @param channel     "stable" | "beta"
 * @param marked      größeres Update laut release.toml (z. B. "2.3.0") oder null
 * @param existingBetaTags  vorhandene Beta-Versionen (z. B. ["2.3.0-beta.1"])
 * @returns Version oder null, wenn kein Release nötig ist
 */
export function nextVersion({ lastStable, messages, channel, marked = null, existingBetaTags = [] }) {
  const bigger = marked && (!lastStable || compare(marked, lastStable) > 0)
  if (!bigger && lastStable && !worthRelease(messages.map(parseCommit))) return null
  const [maj, min, pat] = lastStable ? parts(lastStable) : [0, 1, -1]
  const base = bigger ? marked : `${maj}.${min}.${pat + 1}`
  if (channel === 'stable') return base
  const n = existingBetaTags.filter((t) => t.startsWith(`${base}-beta.`)).map((t) => Number(t.split('-beta.')[1])).reduce((a, b) => Math.max(a, b), 0)
  return `${base}-beta.${n + 1}`
}

/** Name für Menschen: „2.2“ statt „2.2.0“. */
export const label = (v) => v.replace(/^(\d+\.\d+)\.0$/, '$1')

const SECTIONS = [
  ['feat', 'Neu'],
  ['fix', 'Fehlerbehebungen'],
  ['perf', 'Performance'],
  ['refactor', 'Überarbeitet'],
]

export function changelog(messages) {
  const commits = messages.map(parseCommit)
  const out = []
  const breaking = commits.filter((c) => c.breaking)
  if (breaking.length) out.push('### Breaking Changes', ...breaking.map((c) => `- ${c.subject}`), '')
  for (const [type, title] of SECTIONS) {
    const items = commits.filter((c) => c.type === type && !c.breaking)
    if (items.length) out.push(`### ${title}`, ...items.map((c) => `- ${c.scope ? `**${c.scope}:** ` : ''}${c.subject}`), '')
  }
  return out.join('\n').trim()
}

/** Der fertige Text: von Hand geschrieben, dahinter die Liste. Nur wenn beides fehlt, ein kurzer Satz. */
export function notes(own, messages) {
  return [own.trim(), changelog(messages)].filter(Boolean).join('\n\n') || 'Kleinere Verbesserungen.'
}
