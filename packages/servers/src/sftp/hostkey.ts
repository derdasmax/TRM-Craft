import { createHash } from 'node:crypto'
import { utils } from 'ssh2'

/** Erzeugt einen neuen Ed25519-Host-Key (privater Schlüssel im OpenSSH-Format). */
export function generateHostKey(): string {
  return utils.generateKeyPairSync('ed25519').private
}

/** Fingerprint im üblichen Format „SHA256:…“, wie ihn WinSCP, FileZilla und OpenSSH anzeigen. */
export function fingerprint(privateOrPublicKey: string): string {
  const k = utils.parseKey(privateOrPublicKey)
  if (k instanceof Error) throw k
  const blob = k.getPublicSSH()
  return 'SHA256:' + createHash('sha256').update(blob).digest('base64').replace(/=+$/, '')
}

/** Öffentlicher Schlüssel als Textzeile („ssh-ed25519 AAAA…“), für die Anzeige. */
export function publicLine(privateKey: string): string {
  const k = utils.parseKey(privateKey)
  if (k instanceof Error) throw k
  return `${k.type} ${k.getPublicSSH().toString('base64')}`
}
