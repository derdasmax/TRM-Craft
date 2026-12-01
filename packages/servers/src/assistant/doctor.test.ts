import { describe, expect, it } from 'vitest'
import { ModDoctor } from './doctor'

/** Ein Ersatz-Server: stürzt ab, solange eine „schlechte“ Mod aktiv ist (oder mehrere zusammen). */
function world(mods: string[], bad: string[][]) {
  const on = new Map(mods.map((m) => [m, true]))
  const tries: string[] = []
  let backups = 0
  const d = {
    list: async () => mods.map((file) => ({ file, enabled: on.get(file)! })),
    toggle: async (_id: string, file: string, enabled: boolean) => { on.set(file, enabled) },
    stop: async () => {},
    tryStart: async () => { tries.push([...on].filter(([, e]) => e).map(([f]) => f).join(',')); return bad.some((set) => set.every((m) => on.get(m))) ? 'crash' as const : 'ok' as const },
    backup: async () => { backups++ },
    emit: () => {},
  }
  return { d, on, tries, backups: () => backups }
}
const many = Array.from({ length: 16 }, (_, i) => `mod${i}.jar`)

describe('Mod-Doktor (Halbierung)', () => {
  it('findet die schuldige Mod mit wenigen Neustarts und behält alle anderen', async () => {
    const w = world(many, [['mod11.jar']])
    const doc = new ModDoctor(w.d)
    const s = await doc.run('s')
    expect(s.phase).toBe('done'); expect(s.culprit).toBe('mod11.jar')
    expect(w.on.get('mod11.jar')).toBe(false)
    for (const m of many.filter((m) => m !== 'mod11.jar')) expect(w.on.get(m), m).toBe(true)
    expect(w.tries.length).toBeLessThanOrEqual(1 + 4 + 1) // Grundtest + log2(16) Schritte + Bestätigung
    expect(w.backups()).toBe(1)
  })
  it('findet jede einzelne Mod (alle Positionen)', async () => {
    for (const bad of many) { const w = world(many, [[bad]]); const s = await new ModDoctor(w.d).run('s'); expect(s.culprit, bad).toBe(bad) }
  })
  it('meldet, wenn kein Absturz zu reproduzieren ist', async () => {
    const w = world(many, []); const s = await new ModDoctor(w.d).run('s')
    expect(s.phase).toBe('done'); expect(s.culprit).toBeUndefined(); expect(s.message).toMatch(/kein Fehler/)
  })
  it('wirken zwei Mods nur zusammen, wird eine der beiden abgeschaltet und der Rest bleibt an', async () => {
    const w = world(many, [['mod3.jar', 'mod12.jar']]); const s = await new ModDoctor(w.d).run('s')
    expect(s.phase).toBe('done'); expect(['mod3.jar', 'mod12.jar']).toContain(s.culprit)
    expect([...w.on.values()].filter((e) => !e)).toHaveLength(1)
  })
  it('stürzt der Server auch ohne die verdächtige Mod ab, ist alles wieder wie vorher', async () => {
    const w = world(many, [['mod3.jar'], ['mod12.jar']]); const s = await new ModDoctor(w.d).run('s')
    expect(s.phase).toBe('failed'); for (const m of many) expect(w.on.get(m), m).toBe(true)
  })
  it('„Rückgängig“ schaltet auch die gefundene Mod wieder an', async () => {
    const w = world(many, [['mod5.jar']]); const doc = new ModDoctor(w.d)
    await doc.run('s'); expect(w.on.get('mod5.jar')).toBe(false)
    await doc.undo(); expect(w.on.get('mod5.jar')).toBe(true); expect(doc.state.phase).toBe('cancelled')
  })
  it('lässt vorher abgeschaltete Mods abgeschaltet', async () => {
    const w = world(many, [['mod2.jar']]); w.on.set('mod9.jar', false)
    await new ModDoctor(w.d).run('s')
    expect(w.on.get('mod9.jar')).toBe(false)
  })
  it('ohne aktive Mods gibt es eine verständliche Meldung', async () => {
    const w = world([], []); const s = await new ModDoctor(w.d).run('s')
    expect(s.phase).toBe('failed'); expect(s.message).toMatch(/keine Mods/)
  })
})
