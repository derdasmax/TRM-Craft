/**
 * Federn nach Apple: `response` sagt, wie schnell der Wert ankommt (Sekunden), `damping` 1 bedeutet ohne Überschwingen.
 * Eine Feder startet immer beim gerade sichtbaren Wert und nimmt ihr Tempo mit, deshalb lässt sie sich jederzeit umlenken.
 */
export interface SpringOptions { response?: number; damping?: number }

/** Ort und Tempo nach `t` Sekunden, `d` ist der Abstand zum Ziel. Geschlossene Formel, damit ausgefallene Bilder nichts verfälschen. */
export function springAt(d: number, v: number, t: number, response = 0.35, damping = 1): [number, number] {
  const w = (2 * Math.PI) / response
  if (damping >= 1) {
    const c = v + w * d
    const e = Math.exp(-w * t)
    return [(d + c * t) * e, (c - w * (d + c * t)) * e]
  }
  const wd = w * Math.sqrt(1 - damping * damping)
  const a = damping * w
  const e = Math.exp(-a * t)
  const b = (v + a * d) / wd
  const [s, c] = [Math.sin(wd * t), Math.cos(wd * t)]
  return [e * (d * c + b * s), e * ((b * wd - a * d) * c - (d * wd + a * b) * s)]
}

/** Bewegung aus: Systemeinstellung, „reduziert/aus“ oder ruhige Darstellung. Werte springen dann direkt ans Ziel. */
export function motionOff(): boolean {
  const d = document.documentElement.dataset
  return d.calm === '1' || d.motion === 'reduced' || d.motion === 'off' || (typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches)
}

const running = new Set<Spring>()
let frame = 0
let last = 0
function tick(now: number) {
  // Nach einer Pause (Fenster verdeckt) nicht in einem Riesenschritt springen.
  const dt = Math.min(0.064, Math.max(0.001, (now - last) / 1000))
  last = now
  for (const s of [...running]) s.step(dt)
  frame = running.size ? requestAnimationFrame(tick) : 0
}

export class Spring {
  velocity = 0
  target: number
  constructor(public value: number, private readonly onUpdate: (v: number) => void, private readonly o: SpringOptions & { onRest?: () => void; precision?: number } = {}) { this.target = value }
  /** Neues Ziel. `velocity` übergibt das Tempo eines Zeigers beim Loslassen (Einheit je Sekunde). */
  to(target: number, velocity?: number): void {
    this.target = target
    if (velocity !== undefined) this.velocity = velocity
    if (motionOff()) return this.jump(target)
    if (Math.abs(target - this.value) < this.eps && Math.abs(this.velocity) < this.eps * 10) return this.jump(target)
    running.add(this)
    if (!frame) { last = performance.now(); frame = requestAnimationFrame(tick) }
  }
  jump(value: number): void {
    running.delete(this)
    this.value = this.target = value
    this.velocity = 0
    this.onUpdate(value)
    this.o.onRest?.()
  }
  stop(): void { running.delete(this); this.velocity = 0 }
  private get eps() { return this.o.precision ?? 0.1 }
  step(dt: number): void {
    const [d, v] = springAt(this.value - this.target, this.velocity, dt, this.o.response, this.o.damping)
    if (Math.abs(d) < this.eps && Math.abs(v) < this.eps * 10) return this.jump(this.target)
    this.value = this.target + d
    this.velocity = v
    this.onUpdate(this.value)
  }
}

/** Fertige Stützstellen einer Feder von 0 nach 1, für Animationen des Browsers (Startanimation). */
export function springKeys(response: number, damping = 1, n = 24): { duration: number; values: number[] } {
  const duration = response * (damping < 1 ? 1.7 : 1.35)
  return { duration, values: Array.from({ length: n + 1 }, (_, i) => (i === n ? 1 : 1 + springAt(-1, 0, (duration * i) / n, response, damping)[0])) }
}
