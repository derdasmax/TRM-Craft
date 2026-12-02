// Berechnet die nächste Version aus Conventional-Commit-Messages.
// Regeln: BREAKING (`!:` oder "BREAKING CHANGE") = Major, feat = Minor,
// fix/perf/refactor = Patch. chore/docs/test/ci/style/build lösen keinen Release aus.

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

export function bumpLevel(commits) {
  let level = null
  for (const c of commits) {
    if (c.breaking) return 'major'
    if (c.type === 'feat') level = 'minor'
    else if (RELEASE_TYPES.has(c.type) && level !== 'minor') level = 'patch'
  }
  return level
}

export function bump(version, level) {
  const [maj, min, pat] = version.split('-')[0].split('.').map(Number)
  if (level === 'major') return `${maj + 1}.0.0`
  if (level === 'minor') return `${maj}.${min + 1}.0`
  return `${maj}.${min}.${pat + 1}`
}

/**
 * @param lastStable  letzte stabile Version (z. B. "1.4.2"), oder null beim ersten Release
 * @param messages    Commit-Messages seit dem letzten stabilen Tag
 * @param channel     "stable" | "beta"
 * @param existingBetaTags  vorhandene Beta-Versionen (z. B. ["1.5.0-beta.1"])
 * @returns Version oder null, wenn kein Release nötig ist
 */
/** `Release-As: 1.0.0` in einer Commit-Message erzwingt diese Version (nur wenn sie höher ist als die letzte stabile). */
export function forcedVersion(messages, lastStable) {
  const cmp = (a, b) => { const x = a.split('.').map(Number), y = b.split('.').map(Number); return x[0] - y[0] || x[1] - y[1] || x[2] - y[2] }
  let best = null
  for (const m of messages) {
    const f = /^Release-As:\s*(\d+\.\d+\.\d+)\s*$/im.exec(m)
    if (f && (!lastStable || cmp(f[1], lastStable) > 0) && (!best || cmp(f[1], best) > 0)) best = f[1]
  }
  return best
}

export function nextVersion({ lastStable, messages, channel, existingBetaTags = [] }) {
  const forced = forcedVersion(messages, lastStable)
  if (forced) {
    if (channel === 'stable') return forced
    const n = existingBetaTags.filter((t) => t.startsWith(`${forced}-beta.`)).map((t) => Number(t.split('-beta.')[1])).reduce((a, b) => Math.max(a, b), 0)
    return `${forced}-beta.${n + 1}`
  }
  const commits = messages.map(parseCommit)
  if (lastStable === null) {
    return channel === 'beta' ? '0.1.0-beta.1' : '0.1.0'
  }
  const level = bumpLevel(commits)
  if (!level) return null
  const base = bump(lastStable, level)
  if (channel === 'stable') return base
  const n = existingBetaTags
    .filter((t) => t.startsWith(`${base}-beta.`))
    .map((t) => Number(t.split('-beta.')[1]))
    .reduce((a, b) => Math.max(a, b), 0)
  return `${base}-beta.${n + 1}`
}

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
  return out.join('\n').trim() || 'Kleinere Verbesserungen.'
}
