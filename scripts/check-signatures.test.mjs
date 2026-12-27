import { createHash, generateKeyPairSync, sign } from 'node:crypto'
import { expect, it } from 'vitest'
import { matches } from './check-signatures.mjs'

const wrap = (b) => Buffer.from(`untrusted comment: x\n${b.toString('base64')}\n`).toString('base64')
function pair(id) {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519')
  const head = (t) => Buffer.concat([Buffer.from(t), Buffer.alloc(8, id)])
  const raw = publicKey.export({ format: 'der', type: 'spki' }).subarray(12)
  return {
    pub: wrap(Buffer.concat([head('Ed'), raw])),
    sig: (f) => wrap(Buffer.concat([head('ED'), sign(null, createHash('blake2b512').update(f).digest(), privateKey)])),
  }
}

it('nimmt nur Signaturen des passenden Schlüssels an', () => {
  const file = Buffer.from('paket'), a = pair(1), b = pair(1), c = pair(2)
  expect(matches(file, a.sig(file), a.pub)).toBe(true)
  expect(matches(Buffer.from('anders'), a.sig(file), a.pub)).toBe(false)
  expect(matches(file, a.sig(file), b.pub)).toBe(false)
  expect(matches(file, a.sig(file), c.pub)).toBe(false)
  expect(matches(file, a.sig(file), '')).toBe(false)
})
