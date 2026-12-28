import { describe, expect, it, vi } from 'vitest'
import { Spring, springAt, springKeys } from './spring'

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms))

describe('Federn', () => {
  it('kritisch gedämpft: kommt an und schwingt nie über', () => {
    let [d, v] = [-100, 0]
    for (let i = 0; i < 60; i++) { [d, v] = springAt(d, v, 1 / 60, 0.35); expect(d).toBeLessThanOrEqual(0) }
    expect(Math.abs(d)).toBeLessThan(0.01)
    // Viele kleine Schritte ergeben dasselbe wie ein großer.
    const [a] = springAt(-100, 40, 0.2, 0.35)
    let [b, w] = [-100, 40]
    for (let i = 0; i < 20; i++) [b, w] = springAt(b, w, 0.01, 0.35)
    expect(b).toBeCloseTo(a, 6)
  })
  it('unterdämpft: schwingt leicht über, Schritte bleiben exakt', () => {
    const k = springKeys(0.4, 0.7)
    expect(Math.max(...k.values)).toBeGreaterThan(1.01)
    expect(k.values[0]).toBeCloseTo(0, 9)
    expect(k.values.at(-1)).toBe(1)
    const [a] = springAt(-1, 3, 0.2, 0.4, 0.7)
    let [b, w] = [-1, 3]
    for (let i = 0; i < 20; i++) [b, w] = springAt(b, w, 0.01, 0.4, 0.7)
    expect(b).toBeCloseTo(a, 6)
  })
  it('lässt sich mitten im Lauf umlenken, ohne zu springen', async () => {
    const seen: number[] = []
    const rest = vi.fn()
    const s = new Spring(0, (v) => seen.push(v), { response: 0.2, onRest: rest })
    s.to(100)
    await wait(60)
    const at = s.value
    expect(at).toBeGreaterThan(0)
    expect(at).toBeLessThan(100)
    const v = s.velocity
    s.to(0)
    expect(s.value).toBe(at)
    expect(s.velocity).toBe(v)
    await wait(700)
    expect(s.value).toBe(0)
    expect(rest).toHaveBeenCalledTimes(1)
  })
  it('springt bei reduzierter Bewegung direkt ans Ziel', () => {
    document.documentElement.dataset.motion = 'reduced'
    const s = new Spring(0, () => {})
    s.to(50)
    expect(s.value).toBe(50)
    delete document.documentElement.dataset.motion
  })
})
