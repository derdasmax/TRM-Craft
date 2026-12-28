export type Pos = { name: string; x: number; y: number; z: number; dim: string }
/** Ein quadratisches Gebiet, das vorab erzeugt wird. */
export interface Area { x: number; z: number; radius: number }
/** Stufen für den Ausschnitt (Blöcke von der Mitte bis zum Rand). Feste Stufen, damit die Karte nicht bei jedem Schritt neu zoomt. */
const STEPS = [48, 96, 192, 384, 768, 1536, 3072, 6144, 12288, 24576, 98304, 393216, 1572864, 6291456, 30_000_000]

/** Ausschnitt, in den alle Spieler passen: Mitte zwischen ihnen, gerundet. `sx`/`sy` reichen von -1 bis 1. */
export function mapView(list: Pos[], area?: Area | null): { extent: number; players: (Pos & { sx: number; sy: number })[]; origin: { x: number; y: number } | null; area: { x: number; y: number; r: number } | null } {
  const square = (cx: number, cz: number, extent: number) => (area ? { x: (area.x - cx) / extent, y: (area.z - cz) / extent, r: area.radius / extent } : null)
  if (!list.length) {
    if (!area) return { extent: STEPS[0]!, players: [], origin: { x: 0, y: 0 }, area: null }
    // Niemand da: Dann zeigt die Karte das Gebiet, das gerade entsteht.
    const extent = Math.ceil((area.radius * 1.3) / 100) * 100
    const o = { x: -area.x / extent, y: -area.z / extent }
    return { extent, players: [], origin: Math.abs(o.x) <= 1.6 && Math.abs(o.y) <= 1 ? o : null, area: square(area.x, area.z, extent) }
  }
  const mid = (v: number[]) => (Math.min(...v) + Math.max(...v)) / 2
  const [mx, mz] = [mid(list.map((p) => p.x)), mid(list.map((p) => p.z))]
  // Der Spawn bleibt im Bild, solange er in der Nähe ist: So sieht man, wo alle im Verhältnis zu ihm stehen.
  const near = Math.hypot(mx, mz) < 600
  const half = (cx: number, cz: number) => Math.max(...list.flatMap((p) => [Math.abs(p.x - cx), Math.abs(p.z - cz)])) * 1.35
  const pick = (need: number) => STEPS.find((s) => s >= need) ?? STEPS.at(-1)!
  let [cx, cz] = [0, 0]
  let extent = pick(half(0, 0))
  if (!near) {
    extent = pick(half(mx, mz))
    const grid = extent / 4
    ;[cx, cz] = [Math.round(mx / grid) * grid, Math.round(mz / grid) * grid]
  }
  const s = (v: number, c: number) => (v - c) / extent
  const o = { x: s(0, cx), y: s(0, cz) }
  return { extent, players: list.map((p) => ({ ...p, sx: s(p.x, cx), sy: s(p.z, cz) })), origin: Math.abs(o.x) <= 1.6 && Math.abs(o.y) <= 1 ? o : null, area: square(cx, cz, extent) }
}
