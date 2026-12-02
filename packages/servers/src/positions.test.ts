import { describe, expect, it } from 'vitest'
import { parseDimension, parsePos, readPositions } from './positions'

describe('Spielerpositionen', () => {
  it('liest Pos aus der RCON-Antwort', () => {
    expect(parsePos('Max has the following entity data: [12.5d, 64.0d, -30.25d]')).toEqual({ x: 12.5, y: 64, z: -30.25 })
    expect(parsePos('Max has the following entity data: [-1.0E-4d, 70d, 5d]')?.y).toBe(70)
    expect(parsePos('No entity was found')).toBeNull()
  })
  it('liest die Dimension (mit und ohne Anführungszeichen)', () => {
    expect(parseDimension('Max has the following entity data: "minecraft:the_nether"')).toBe('the_nether')
    expect(parseDimension('Max has the following entity data: minecraft:overworld')).toBe('overworld')
    expect(parseDimension('Müll')).toBe('overworld')
  })
  it('liefert Positionen, überspringt Fehler und gefährliche Namen', async () => {
    const calls: string[] = []
    const r = await readPositions(['Max', 'Boom; stop', 'Weg'], async (c) => { calls.push(c); if (c.includes('Weg')) throw new Error('x'); return c.endsWith('Pos') ? 'x [1d, 2d, 3d]' : '"minecraft:overworld"' })
    expect(r).toEqual([{ name: 'Max', x: 1, y: 2, z: 3, dim: 'overworld' }])
    expect(calls.some((c) => c.includes(';'))).toBe(false)
  })
})
