// Setzt die Version der App (nur im CI-Build, wird nicht committet). Tauri liest sie aus Cargo.toml.
import { readFileSync, writeFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

export function setVersion(cargoToml, version) {
  if (!/^\d+\.\d+\.\d+(-beta\.\d+)?$/.test(version ?? '')) throw new Error(`Ungültige Version: ${version}`)
  const out = cargoToml.replace(/(\[workspace\.package\][^[]*?\nversion = ")[^"]+(")/, `$1${version}$2`)
  if (!out.includes(`version = "${version}"`)) throw new Error('In Cargo.toml fehlt [workspace.package] version')
  return out
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  writeFileSync('Cargo.toml', setVersion(readFileSync('Cargo.toml', 'utf8'), process.argv[2]))
  console.log(`Cargo.toml -> ${process.argv[2]}`)
}
