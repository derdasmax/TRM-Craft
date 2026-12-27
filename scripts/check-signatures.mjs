// Prüft alle .sig-Dateien unter dem Ordner gegen TRM_UPDATE_PUBKEY, genau wie es der Updater in der App tut (minisign).
import { createHash, createPublicKey, verify } from 'node:crypto'
import { readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'

const second = (b64) => Buffer.from(Buffer.from(b64.trim(), 'base64').toString().split('\n')[1] ?? '', 'base64')

export function matches(file, sig, pub) {
  const p = second(pub), s = second(sig)
  if (p.length !== 42 || s.length !== 74 || !p.subarray(2, 10).equals(s.subarray(2, 10))) return false
  const key = createPublicKey({ key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), p.subarray(10)]), format: 'der', type: 'spki' })
  const data = s.subarray(0, 2).toString() === 'ED' ? createHash('blake2b512').update(file).digest() : file
  return verify(null, data, key, s.subarray(10))
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const dir = process.argv[2]
  const sigs = readdirSync(dir, { recursive: true }).map((f) => join(dir, f)).filter((f) => f.endsWith('.sig'))
  if (!sigs.length) throw new Error('Es gibt keine Signaturen.')
  for (const f of sigs) {
    if (!matches(readFileSync(f.slice(0, -4)), readFileSync(f, 'utf8'), process.env.TRM_UPDATE_PUBKEY ?? '')) {
      throw new Error(`${f} passt nicht zu TRM_UPDATE_PUBKEY. Geheimer und öffentlicher Schlüssel gehören nicht zusammen (docs/release.md).`)
    }
    console.log(`Signatur passt: ${f}`)
  }
}
