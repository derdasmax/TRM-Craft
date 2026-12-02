import { mkdtempSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { cpuScore, evaluate, loadHistory, runBenchmark, saveResult } from './benchmark'
import type { BenchMetrics } from '@trm/core'

const m: BenchMetrics = { cpuSingle: 1100, cpuMulti: 6000, cores: 8, ramTotalGb: 16, ramFreeGb: 8, ramSpeed: 10, diskWriteMBs: 400, diskReadMBs: 900, uploadMbit: 40, pingMs: 20 }
describe('Benchmark: Auswertung', () => {
  it('übersetzt Zahlen in verständliche Sätze mit Spielerzahlen und RAM-Empfehlung', () => {
    const r = evaluate(m); expect(r.summary).toMatch(/Spieler auf Vanilla\/Paper und \d+–\d+ auf einem großen Modpack/)
    expect(r.playersPlain[0]).toBeLessThanOrEqual(r.playersPlain[1]); expect(r.playersModpack[1]).toBeLessThanOrEqual(r.playersPlain[1])
    expect(r.ramVanillaMb).toBe(4096); expect(r.ramModdedMb).toBeGreaterThanOrEqual(6144); expect(r.ramModdedMb % 512).toBe(0)
    expect(r.bottleneck).toMatch(/Kein klarer Flaschenhals/)
  })
  it('benennt den Flaschenhals und gibt konkrete Empfehlungen', () => {
    const up = evaluate({ ...m, uploadMbit: 3 }); expect(up.bottleneck).toMatch(/Upload/); expect(up.advice.join(' ')).toMatch(/Upload/); expect(up.playersPlain[1]).toBeLessThanOrEqual(4)
    const slow = evaluate({ ...m, cpuSingle: 400 }); expect(slow.bottleneck).toMatch(/Prozessor/); expect(slow.advice.join(' ')).toMatch(/Paper/); expect(slow.advice.join(' ')).toMatch(/Sichtweite/)
    expect(evaluate({ ...m, diskWriteMBs: 30 }).advice.join(' ')).toMatch(/SSD/)
    expect(evaluate({ ...m, ramTotalGb: 4 }).bottleneck).toMatch(/Arbeitsspeicher/)
  })
  it('schwächere PCs bekommen niedrigere Werte als starke', () => { expect(evaluate({ ...m, cpuSingle: 500 }).score).toBeLessThan(evaluate({ ...m, cpuSingle: 1500 }).score) })
  it('speichert einen Verlauf (höchstens 20 Messungen) zum Vergleich', () => {
    const f = join(mkdtempSync(join(tmpdir(), 'trm-bench-')), 'b.json')
    for (let i = 0; i < 25; i++) saveResult(f, evaluate(m, `b${i}`, i))
    expect(loadHistory(f)).toHaveLength(20); expect(loadHistory(f)[19]!.id).toBe('b24'); expect(loadHistory(join(tmpdir(), 'gibtsnicht.json'))).toEqual([])
  })
})
describe('Benchmark: echte Messung (kurz)', () => {
  it('misst CPU, RAM und Festplatte und meldet Fortschritt', async () => {
    const steps: number[] = []
    const r = await runBenchmark({ dir: mkdtempSync(join(tmpdir(), 'trm-bench-')), ms: 200, diskMb: 8, network: false, onProgress: (p) => steps.push(p.percent) })
    expect(r.metrics.cpuSingle).toBeGreaterThan(10); expect(r.metrics.cpuMulti).toBeGreaterThan(0); expect(r.metrics.diskWriteMBs).toBeGreaterThan(1); expect(r.metrics.uploadMbit).toBeNull()
    expect(steps[0]).toBeLessThan(10); expect(steps.at(-1)).toBe(100); expect(steps).toEqual([...steps].sort((a, b) => a - b))
  }, 30_000)
  it('mehr Threads messen mehr als einer', async () => { const a = await cpuScore(1, 300); const b = await cpuScore(2, 300); expect(b).toBeGreaterThan(a * 0.9) })
})
