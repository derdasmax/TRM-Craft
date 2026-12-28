// Sammelt die gebauten Pakete, gibt ihnen feste Namen und schreibt die Update-Listen:
//   latest.json              für die Rust-Version (Tauri-Updater, jede Datei signiert)
//   latest.yml und beta.yml  für die alte Electron-Version: Ihr Updater lädt damit den neuen Installer (Brücken-Update)
// Aufruf: node scripts/release-files.mjs <version> <ordner-mit-paketen> <zielordner> [notes.md]
import { createHash } from 'node:crypto'
import { copyFileSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'

const BASE = 'https://github.com/derdasmax/TRM-Craft/releases/download'

/** Endung → [Name im Release, Kennungen für den Tauri-Updater] */
export const kinds = (v) => ({
  '-setup.exe': [`TRM-Craft-Setup-${v}.exe`, ['windows-x86_64-nsis', 'windows-x86_64']],
  // Bis 2.1 gab es ein MSI. Wer es benutzt, findet keine eigene Datei mehr und bekommt den stillen Installer (`windows-x86_64`).
  // Nur noch für die erste Installation, und falls der Benutzerordner keine Programme erlaubt.
  '.deb': [`trm-craft_${v}_amd64.deb`, ['linux-x86_64-deb']],
  '.tar.gz': [`TRM-Craft-${v}-linux-x86_64.tar.gz`, ['linux-x86_64-user']],
  '.AppImage': [`TRM-Craft-${v}-x86_64.AppImage`, ['linux-x86_64-appimage', 'linux-x86_64']],
})

const walk = (dir) => readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)]))

export function latestJson(version, notes, date, files) {
  const platforms = {}
  for (const f of files) for (const t of f.targets) platforms[t] = { signature: f.signature, url: `${BASE}/v${version}/${f.name}` }
  return { version, notes, pub_date: date, platforms }
}

export function latestYml(version, date, name, data) {
  const sha = createHash('sha512').update(data).digest('base64')
  return [`version: ${version}`, 'files:', `  - url: ${name}`, `    sha512: ${sha}`, `    size: ${data.length}`, `path: ${name}`, `sha512: ${sha}`, `releaseDate: '${date}'`, ''].join('\n')
}

export function collect(version, from, to, notes, date = new Date().toISOString()) {
  mkdirSync(to, { recursive: true })
  const all = walk(from)
  const files = []
  for (const [end, [name, targets]] of Object.entries(kinds(version))) {
    const hits = all.filter((f) => f.endsWith(end))
    if (hits.length !== 1) throw new Error(`Erwartet genau eine Datei *${end}, gefunden: ${hits.length}`)
    let signature
    try { signature = readFileSync(`${hits[0]}.sig`, 'utf8').trim() } catch { throw new Error(`Die Signatur zu ${name} fehlt. Ist TAURI_SIGNING_PRIVATE_KEY gesetzt?`) }
    if (!signature) throw new Error(`Die Signatur zu ${name} ist leer.`)
    copyFileSync(hits[0], join(to, name))
    files.push({ name, targets, signature, size: statSync(hits[0]).size })
  }
  const exe = files.find((f) => f.name.endsWith('.exe'))
  writeFileSync(join(to, 'latest.json'), `${JSON.stringify(latestJson(version, notes, date, files), null, 2)}\n`)
  const yml = latestYml(version, date, exe.name, readFileSync(join(to, exe.name)))
  // Electron-Nutzer im Beta-Kanal lesen beta.yml, alle anderen latest.yml. Betas der Rust-Version bekommen nur Beta-Nutzer.
  writeFileSync(join(to, 'beta.yml'), yml)
  if (!version.includes('-')) writeFileSync(join(to, 'latest.yml'), yml)
  return files
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const [version, from, to, notes] = process.argv.slice(2)
  for (const f of collect(version, from, to, notes ? readFileSync(notes, 'utf8') : '')) console.log(`${f.name}  ${(f.size / 1e6).toFixed(1)} MB`)
}
