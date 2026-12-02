import { describe, expect, it } from 'vitest'
import { adviseServer } from './perfAdvice'

const mk = (n: number, f: (i: number) => Partial<{ ramMb: number; tps: number }>) => Array.from({ length: n }, (_, i) => ({ t: i, cpu: 50, players: 2, ramMb: 1000, ...f(i) }))
const base = { ramMb: 4096, jvmPreset: 'aikar', props: {}, systemMb: 16384, running: true }

describe('Leistungs-Assistent', () => {
  it('zu wenig Daten', () => { expect(adviseServer({ ...base, samples: mk(3, () => ({})) })[0]!.id).toBe('few-data') })
  it('RAM knapp -> erhöhen (begrenzt auf 70 % des PCs)', () => {
    const a = adviseServer({ ...base, samples: mk(30, () => ({ ramMb: 4000 })) })
    expect(a[0]).toMatchObject({ id: 'ram-low', apply: { kind: 'ram', ramMb: 6144 } })
    const small = adviseServer({ ...base, systemMb: 6000, samples: mk(30, () => ({ ramMb: 4000 })) })
    expect(small[0]).toMatchObject({ id: 'ram-low' }); expect(small[0]!.apply).toBeUndefined() // 70 % von 6 GB = 4096: schon am Limit
  })
  it('viel zu viel RAM -> senken', () => {
    const a = adviseServer({ ...base, ramMb: 8192, samples: mk(30, () => ({ ramMb: 1500 })) })
    expect(a[0]).toMatchObject({ id: 'ram-high' }); expect((a[0]!.apply as { ramMb: number }).ramMb).toBeLessThan(8192)
  })
  it('niedrige TPS -> Sichtweite, bei kleiner Sichtweite nur Hinweis', () => {
    const s = mk(30, () => ({ ramMb: 2500, tps: 14 }))
    expect(adviseServer({ ...base, props: { 'view-distance': '12' }, samples: s })[0]).toMatchObject({ id: 'tps', apply: { kind: 'props', values: { 'view-distance': '8', 'simulation-distance': '6' } } })
    const none = adviseServer({ ...base, props: { 'view-distance': '6', 'simulation-distance': '4' }, samples: s })[0]!
    expect(none.id).toBe('tps'); expect(none.apply).toBeUndefined()
  })
  it('Aikar-Profil bei großen Servern', () => {
    expect(adviseServer({ ...base, jvmPreset: 'none', samples: mk(30, () => ({ ramMb: 2500 })) }).some((x) => x.id === 'preset')).toBe(true)
    expect(adviseServer({ ...base, jvmPreset: 'none', ramMb: 2048, samples: mk(30, () => ({ ramMb: 1500 })) }).some((x) => x.id === 'preset')).toBe(false)
  })
  it('alles gut -> eine grüne Meldung', () => {
    const a = adviseServer({ ...base, samples: mk(30, () => ({ ramMb: 2500, tps: 20 })) })
    expect(a).toHaveLength(1); expect(a[0]).toMatchObject({ id: 'ok', level: 'good' })
  })
})
