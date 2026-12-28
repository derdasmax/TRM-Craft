import { describe, expect, it } from 'vitest'
import { mapView } from './mapView'

const p = (name: string, x: number, z: number) => ({ name, x, y: 64, z, dim: 'overworld' })

describe('Ausschnitt der Live-Karte', () => {
  it('hält alle Spieler im Bild, nah am Spawn und weit weg', () => {
    for (const list of [[p('a', 5, 5)], [p('a', -400, 200), p('b', 90, -300)], [p('a', 120_000, -90_000), p('b', 120_300, -90_100)], [p('a', 29_999_900, 0), p('b', -29_999_900, 0)]]) {
      for (const q of mapView(list).players) { expect(Math.abs(q.sx)).toBeLessThanOrEqual(1); expect(Math.abs(q.sy)).toBeLessThanOrEqual(1) }
    }
  })
  it('zoomt nah heran, wenn alle weit draußen zusammenstehen', () => {
    const v = mapView([p('a', 120_000, -90_000), p('b', 120_040, -90_010)])
    expect(v.extent).toBe(48)
    expect(v.origin).toBeNull()
  })
  it('ändert den Ausschnitt nicht bei jedem Schritt', () => {
    expect(mapView([p('a', 60, 0)]).extent).toBe(mapView([p('a', 64, 3)]).extent)
  })
  it('zeigt ohne Spieler das Gebiet, das gerade entsteht', () => {
    const v = mapView([], { x: 1000, z: 0, radius: 2000 })
    expect(v.extent).toBe(2600)
    expect(v.area).toMatchObject({ x: 0, y: 0 })
    expect(v.area!.r).toBeLessThan(1)
    expect(v.origin!.x).toBeLessThan(0)
    expect(mapView([{ name: 'a', x: 10, y: 0, z: 10, dim: 'overworld' }], { x: 0, z: 0, radius: 96 })).toMatchObject({ extent: 48, area: { x: 0, y: 0, r: 2 } })
  })
})
