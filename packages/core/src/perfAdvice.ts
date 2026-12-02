import type { StatsSample } from './ops'

export type AdviceApply =
  | { kind: 'ram'; ramMb: number }
  | { kind: 'props'; values: Record<string, string> }
  | { kind: 'preset'; jvmPreset: 'aikar' }

export interface Advice {
  id: 'ram-low' | 'ram-high' | 'tps' | 'preset' | 'ok' | 'few-data'
  level: 'good' | 'info' | 'warn'
  title: string
  why: string
  apply?: AdviceApply
  applyLabel?: string
}

export interface AdviceInput {
  ramMb: number
  jvmPreset: string
  samples: StatsSample[]
  props: Record<string, string>
  systemMb: number
  running: boolean
}

const median = (xs: number[]) => { const s = [...xs].sort((a, b) => a - b); return s.length ? s[Math.floor(s.length / 2)]! : 0 }
const round512 = (n: number) => Math.max(1024, Math.round(n / 512) * 512)

/** Leistungs-Assistent: leitet aus den letzten Messwerten konkrete, einzeln anwendbare Empfehlungen ab. */
export function adviseServer(i: AdviceInput): Advice[] {
  const out: Advice[] = []
  const recent = i.samples.slice(-60)
  if (recent.length < 10) return [{ id: 'few-data', level: 'info', title: 'Noch zu wenig Messwerte', why: i.running ? 'Lass den Server ein paar Minuten laufen, dann kann der Assistent sinnvoll raten.' : 'Starte den Server und spiele eine Weile. Danach kann der Assistent sinnvoll raten.' }]
  const cap = Math.min(16384, Math.floor(i.systemMb * 0.7 / 512) * 512)
  const ramMed = median(recent.map((s) => s.ramMb))
  const ramMax = Math.max(...recent.map((s) => s.ramMb))
  if (ramMed >= i.ramMb * 0.95 && i.ramMb < cap) {
    const next = Math.min(cap, round512(i.ramMb * 1.5))
    out.push({ id: 'ram-low', level: 'warn', title: 'Dem Server geht der Arbeitsspeicher aus', why: `Er nutzt meist über 95 % der zugewiesenen ${(i.ramMb / 1024).toFixed(1)} GB. Das führt zu Ruckeln und Abstürzen.`, apply: { kind: 'ram', ramMb: next }, applyLabel: `Auf ${(next / 1024).toFixed(1)} GB erhöhen` })
  } else if (ramMed >= i.ramMb * 0.95) {
    out.push({ id: 'ram-low', level: 'warn', title: 'Der Arbeitsspeicher ist ausgereizt', why: `Der Server nutzt fast alles, was er darf (${(i.ramMb / 1024).toFixed(1)} GB), und dein PC hat nicht mehr viel übrig. Weniger Mods/Plugins, kleinere Sichtweite oder mehr RAM im PC helfen.` })
  } else if (recent.length >= 20 && ramMax < i.ramMb * 0.4 && i.ramMb > 2048) {
    const next = Math.max(2048, round512(ramMax * 1.8))
    out.push({ id: 'ram-high', level: 'info', title: 'Der Server bekommt mehr RAM als er braucht', why: `Höchstens ${(ramMax / 1024).toFixed(1)} GB genutzt von ${(i.ramMb / 1024).toFixed(1)} GB. Weniger RAM spart Platz für andere Programme und kann die Speicherbereinigung verbessern.`, apply: { kind: 'ram', ramMb: next }, applyLabel: `Auf ${(next / 1024).toFixed(1)} GB senken` })
  }
  const tps = recent.slice(-12).map((s) => s.tps).filter((v): v is number => v !== undefined)
  if (tps.length >= 4 && tps.reduce((a, b) => a + b, 0) / tps.length < 18) {
    const vd = Number(i.props['view-distance'] ?? 10); const sd = Number(i.props['simulation-distance'] ?? 10)
    if (vd > 8 || sd > 6) out.push({ id: 'tps', level: 'warn', title: 'Der Server hinkt (niedrige TPS)', why: `Im Schnitt nur ${(tps.reduce((a, b) => a + b, 0) / tps.length).toFixed(1)} von 20 TPS. Eine kleinere Sichtweite entlastet ihn spürbar.`, apply: { kind: 'props', values: { 'view-distance': String(Math.min(vd, 8)), 'simulation-distance': String(Math.min(sd, 6)) } }, applyLabel: 'Sichtweite auf 8 / 6 senken' })
    else out.push({ id: 'tps', level: 'warn', title: 'Der Server hinkt (niedrige TPS)', why: 'Die Sichtweite ist schon klein. Meist hilft dann der Profiler (spark), um Mods, Plugins oder Farmen zu finden, die bremsen.' })
  }
  if (i.jvmPreset === 'none' && i.ramMb >= 4096) out.push({ id: 'preset', level: 'info', title: 'Optimierte Java-Startparameter sind aus', why: 'Das Aikar-Profil sorgt bei Servern ab 4 GB für gleichmäßigere Speicherbereinigung und weniger Ruckler.', apply: { kind: 'preset', jvmPreset: 'aikar' }, applyLabel: 'Aikar-Profil einschalten' })
  if (out.length === 0) out.push({ id: 'ok', level: 'good', title: 'Alles im grünen Bereich', why: 'RAM, TPS und Startparameter sehen gut aus. Nichts zu tun.' })
  return out
}
