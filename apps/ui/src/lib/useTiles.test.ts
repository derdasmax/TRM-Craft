import { describe, expect, it } from 'vitest'
import { moveTile, tileOrder } from './useTiles'

const std = ['a', 'b', 'c', 'd']
describe('Reihenfolge der Kacheln', () => {
  it('Standard, wenn nichts gespeichert ist', () => expect(tileOrder([], std)).toEqual(std))
  it('behält die eigene Ordnung, wirft Unbekanntes und Doppeltes weg', () => expect(tileOrder(['d', 'x', 'a', 'd', 'b', 'c'], std)).toEqual(['d', 'a', 'b', 'c']))
  it('neue Kacheln kommen hinter ihren Nachbarn', () => expect(tileOrder(['d', 'b', 'a'], std)).toEqual(['d', 'b', 'c', 'a']))
  it('verschiebt und bleibt in den Grenzen', () => {
    expect(moveTile(std, 'a', 2)).toEqual(['b', 'c', 'a', 'd'])
    expect(moveTile(std, 'a', 99)).toEqual(['b', 'c', 'd', 'a'])
    expect(moveTile(std, 'd', -5)).toEqual(['d', 'a', 'b', 'c'])
  })
})
