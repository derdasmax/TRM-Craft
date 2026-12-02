/** Benchmark (Einstellungen → Leistung). */
export interface BenchMetrics {
  /** Rechenleistung eines Kerns (Millionen Rechenschritte pro Sekunde). */
  cpuSingle: number
  cpuMulti: number
  cores: number
  ramTotalGb: number
  ramFreeGb: number
  /** Arbeitsspeicher-Kopiergeschwindigkeit in GB/s. */
  ramSpeed: number
  diskWriteMBs: number
  diskReadMBs: number
  /** Upload in Mbit/s (null = nicht gemessen). */
  uploadMbit: number | null
  /** Antwortzeit zu playit.gg in ms (null = nicht gemessen). */
  pingMs: number | null
}
export interface BenchAdvice { text: string }
export interface BenchResult {
  id: string
  at: number
  metrics: BenchMetrics
  /** Verständliche Auswertung. */
  summary: string
  playersPlain: [number, number]
  playersModpack: [number, number]
  ramVanillaMb: number
  ramModdedMb: number
  bottleneck: string
  advice: string[]
  /** 0–100 für den Vergleich mit früheren Messungen. */
  score: number
}
export interface BenchProgress { step: string; percent: number }
