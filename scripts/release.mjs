// Ermittelt Version + Changelog für den aktuellen Push. Aufruf in CI:
//   node scripts/release.mjs --channel stable|beta
// Schreibt `version`, `skip` und `tag` nach $GITHUB_OUTPUT und die Notes nach release-notes.md.
import { execFileSync } from 'node:child_process'
import { appendFileSync, existsSync, readFileSync, writeFileSync } from 'node:fs'
import { changelog, compare, label, markedVersion, nextVersion } from './version.mjs'

const git = (...args) => execFileSync('git', args, { encoding: 'utf8' }).trim()
const channel = process.argv.includes('--channel') ? process.argv[process.argv.indexOf('--channel') + 1] : 'stable'
if (!['stable', 'beta'].includes(channel)) throw new Error(`Unbekannter Kanal: ${channel}`)

const tags = git('tag', '--list', 'v*').split('\n').filter(Boolean).map((t) => t.slice(1))
const stable = tags.filter((t) => !t.includes('-')).sort(compare)
const lastStable = stable.length ? stable[stable.length - 1] : null
const range = lastStable ? [`v${lastStable}..HEAD`] : ['HEAD']
const messages = git('log', ...range, '--format=%B%x1e').split('\x1e').map((m) => m.trim()).filter(Boolean)

const marked = markedVersion(existsSync('release.toml') ? readFileSync('release.toml', 'utf8') : '')
const version = nextVersion({ lastStable, messages, channel, marked, existingBetaTags: tags.filter((t) => t.includes('-beta.')) })
const out = process.env.GITHUB_OUTPUT
const emit = (k, v) => (out ? appendFileSync(out, `${k}=${v}\n`) : console.log(`${k}=${v}`))

if (!version) {
  console.log('Weder Änderungen am Programm (feat/fix/perf/refactor) noch ein größeres Update in release.toml. Kein Release.')
  emit('skip', 'true')
} else {
  // Große Versionen haben einen von Hand geschriebenen Text (auch für ihre Betas); er steht vor der Liste der Änderungen.
  const own = `docs/releases/${version.split('-')[0]}.md`
  writeFileSync('release-notes.md', `${existsSync(own) ? `${readFileSync(own, 'utf8').trim()}\n\n` : ''}${changelog(messages)}\n`)
  emit('skip', 'false')
  emit('version', version)
  emit('tag', `v${version}`)
  emit('name', label(version))
  console.log(`Nächste Version: ${version} (Kanal ${channel}, zuletzt stabil ${lastStable ?? 'keine'})`)
}
