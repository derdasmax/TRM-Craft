import { randomBytes } from 'node:crypto'
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync, openSync, writeSync, fsyncSync, closeSync, readSync } from 'node:fs'
import { cpus, freemem, totalmem } from 'node:os'
import { join } from 'node:path'
import { Worker } from 'node:worker_threads'
import type { BenchMetrics, BenchProgress, BenchResult } from '@trm/core'

const WORKER = `
const { parentPort, workerData } = require('node:worker_threads')
const end = Date.now() + workerData.ms
let n = 0, x = 1
while (Date.now() < end) { for (let i = 0; i < 200000; i++) { x = (x * 1664525 + 1013904223) >>> 0; x ^= x >>> 13 } n += 200000 }
parentPort.postMessage({ n, x })`

/** Misst, wie viele einfache Rechenschritte pro Sekunde ein Kern (bzw. alle Kerne) schafft. In Worker-Threads, damit die App flüssig bleibt. */
export function cpuScore(threads: number, ms: number): Promise<number> {
  return Promise.all(Array.from({ length: threads }, () => new Promise<number>((resolve, reject) => {
    const w = new Worker(WORKER, { eval: true, workerData: { ms } })
    w.once('message', (m: { n: number }) => resolve(m.n / (ms / 1000) / 1e6)); w.once('error', reject)
  }))).then((a) => a.reduce((s, v) => s + v, 0))
}

function ramSpeedGbs(ms: number): number {
  const a = Buffer.allocUnsafe(64 * 1024 * 1024), b = Buffer.allocUnsafe(64 * 1024 * 1024); a.fill(1)
  const end = Date.now() + ms; let bytes = 0; const t0 = Date.now()
  while (Date.now() < end) { a.copy(b); bytes += a.length }
  return bytes / 1073741824 / ((Date.now() - t0) / 1000)
}

function diskMBs(dir: string, mb: number): { write: number; read: number } {
  mkdirSync(dir, { recursive: true })
  const f = join(dir, 'benchmark.tmp'); const chunk = randomBytes(1024 * 1024)
  const fd = openSync(f, 'w'); const t0 = performance.now()
  for (let i = 0; i < mb; i++) writeSync(fd, chunk)
  fsyncSync(fd); closeSync(fd)
  const write = mb / ((performance.now() - t0) / 1000)
  const rfd = openSync(f, 'r'); const buf = Buffer.allocUnsafe(1024 * 1024); const t1 = performance.now()
  for (let i = 0; i < mb; i++) readSync(rfd, buf, 0, buf.length, i * buf.length)
  closeSync(rfd)
  const read = mb / ((performance.now() - t1) / 1000)
  rmSync(f, { force: true })
  return { write, read }
}

async function uploadMbit(fetchImpl: typeof fetch): Promise<number | null> {
  try {
    const body = randomBytes(6 * 1024 * 1024); const t0 = performance.now()
    const r = await fetchImpl('https://speed.cloudflare.com/__up', { method: 'POST', body, headers: { 'content-type': 'application/octet-stream' }, signal: AbortSignal.timeout(20_000) })
    if (!r.ok) return null
    return (body.length * 8) / 1e6 / ((performance.now() - t0) / 1000)
  } catch { return null }
}
async function pingMs(fetchImpl: typeof fetch): Promise<number | null> {
  try { const t: number[] = []; for (let i = 0; i < 3; i++) { const t0 = performance.now(); await fetchImpl('https://api.playit.gg', { method: 'HEAD', signal: AbortSignal.timeout(5000) }); t.push(performance.now() - t0) } return Math.round(t.sort((a, b) => a - b)[1]!) } catch { return null }
}

/** Aus den Messwerten verständliche Aussagen machen. */
export function evaluate(m: BenchMetrics, id = `b-${Date.now()}`, at = Date.now()): BenchResult {
  // Ein Kern von ~1100 Mio. Schritten/s entspricht einem durchschnittlichen modernen Laptop (Referenz = 60 Punkte).
  const single = Math.min(100, Math.round((m.cpuSingle / 1100) * 60))
  const plainHi = Math.max(2, Math.round(single / 6)), plainLo = Math.max(2, Math.round(single / 9))
  const modLo = Math.max(1, Math.round(single / 16)), modHi = Math.max(2, Math.round(single / 11))
  const limit = (cap: number) => Math.min(cap, Number.POSITIVE_INFINITY)
  void limit
  const net = m.uploadMbit === null ? Infinity : Math.floor(m.uploadMbit / 0.8) // etwa 0,8 Mbit/s je Spieler
  const playersPlain: [number, number] = [Math.min(plainLo, net), Math.min(plainHi, Math.max(net, 1))]
  const playersModpack: [number, number] = [Math.min(modLo, net), Math.min(modHi, Math.max(net, 1))]
  const ramVanillaMb = m.ramTotalGb >= 16 ? 4096 : m.ramTotalGb >= 8 ? 3072 : 2048
  const ramModdedMb = Math.min(Math.floor((m.ramTotalGb * 1024 * 0.6) / 512) * 512, m.ramTotalGb >= 16 ? 8192 : 6144)
  const issues: [string, number][] = [['der Prozessor (ein Kern)', single < 35 ? 100 - single : 0], ['die Festplatte', m.diskWriteMBs < 60 ? 80 : 0], ['der Upload', m.uploadMbit !== null && m.uploadMbit < 5 ? 90 : m.uploadMbit !== null && m.uploadMbit < 10 ? 50 : 0], ['der Arbeitsspeicher', m.ramTotalGb < 8 ? 85 : 0]]
  const worst = issues.sort((a, b) => b[1] - a[1])[0]!
  const bottleneck = worst[1] > 0 ? `${worst[0][0]!.toUpperCase()}${worst[0].slice(1)} ist der Flaschenhals.` : 'Kein klarer Flaschenhals: Dein PC ist ausgewogen.'
  const advice: string[] = []
  if (single < 45) advice.push('Nimm Paper (oder Purpur) statt Vanilla: Es braucht deutlich weniger Prozessor.', 'Sichtweite auf 8 und Simulationsdistanz auf 6 stellen.', 'Installiere Performance-Mods: Lithium und FerriteCore (Fabric) oder Spark zum Messen.')
  else if (single < 70) advice.push('Paper statt Vanilla spart spürbar Leistung.', 'Sichtweite 8 bis 10 reicht für die meisten.')
  if (m.uploadMbit !== null && m.uploadMbit < 10) advice.push(`Der Upload (${m.uploadMbit.toFixed(1)} Mbit/s) begrenzt die Spielerzahl. Mehr als etwa ${Math.max(1, Math.floor(m.uploadMbit / 0.8))} Spieler gleichzeitig werden ruckeln.`)
  if (m.diskWriteMBs < 60) advice.push('Die Festplatte ist langsam. Lege den Server auf eine SSD, das beschleunigt Start und Speichern.')
  if (m.ramTotalGb < 8) advice.push('Mit weniger als 8 GB RAM bleib bei kleinen Servern ohne viele Mods.')
  if (m.ramFreeGb < 2) advice.push('Gerade ist wenig RAM frei. Schließe Programme vor dem Start (Browser, Spiele).')
  if (m.cores < 4) advice.push('Ein Prozessor mit wenigen Kernen: Betreibe nicht mehrere Server gleichzeitig.')
  if (!advice.length) advice.push('Dein PC ist gut geeignet. Für mehr Spieler hilft vor allem ein guter Upload.')
  const score = Math.round(Math.min(100, single * 0.6 + Math.min(m.diskWriteMBs / 5, 20) + Math.min(m.ramTotalGb, 16) * 1.25))
  const summary = `Dein PC schafft etwa ${playersPlain[0]}–${playersPlain[1]} Spieler auf Vanilla/Paper und ${playersModpack[0]}–${playersModpack[1]} auf einem großen Modpack.`
  return { id, at, metrics: m, summary, playersPlain, playersModpack, ramVanillaMb, ramModdedMb, bottleneck, advice, score }
}

export interface BenchOptions { dir: string; ms?: number; diskMb?: number; network?: boolean; fetchImpl?: typeof fetch; onProgress?: (p: BenchProgress) => void }

/** Führt den Benchmark aus (je Teil ein bis wenige Sekunden). Die App bleibt dabei bedienbar, die schwere Arbeit läuft in Threads. */
export async function runBenchmark(o: BenchOptions): Promise<BenchResult> {
  const ms = o.ms ?? 3000; const cores = Math.max(1, cpus().length); const p = o.onProgress ?? (() => {})
  p({ step: 'Ein Kern wird gemessen …', percent: 5 }); const single = await cpuScore(1, ms)
  p({ step: 'Alle Kerne werden gemessen …', percent: 25 }); const multi = await cpuScore(cores, ms)
  p({ step: 'Arbeitsspeicher wird gemessen …', percent: 45 }); const ramSpeed = ramSpeedGbs(Math.min(ms, 1500))
  p({ step: 'Festplatte wird gemessen …', percent: 60 }); const d = diskMBs(o.dir, o.diskMb ?? 128)
  const f = o.fetchImpl ?? fetch
  p({ step: 'Upload wird gemessen …', percent: 75 }); const up = o.network === false ? null : await uploadMbit(f)
  p({ step: 'Verbindung zu playit wird gemessen …', percent: 92 }); const ping = o.network === false ? null : await pingMs(f)
  p({ step: 'Fertig', percent: 100 })
  return evaluate({ cpuSingle: single, cpuMulti: multi, cores, ramTotalGb: totalmem() / 1073741824, ramFreeGb: freemem() / 1073741824, ramSpeed, diskWriteMBs: d.write, diskReadMBs: d.read, uploadMbit: up, pingMs: ping })
}

export function loadHistory(file: string): BenchResult[] { try { return JSON.parse(readFileSync(file, 'utf8')) as BenchResult[] } catch { return [] } }
export function saveResult(file: string, r: BenchResult): BenchResult[] { const all = [...loadHistory(file), r].slice(-20); mkdirSync(join(file, '..'), { recursive: true }); writeFileSync(file, JSON.stringify(all)); return all }
void existsSync
