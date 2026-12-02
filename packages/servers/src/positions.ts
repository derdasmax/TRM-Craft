/** Auswertung der RCON-Antworten von `data get entity <Name> Pos` und `… Dimension` (Java 1.13+). */
export interface PlayerPos { name: string; x: number; y: number; z: number; dim: string }

export function parsePos(text: string): { x: number; y: number; z: number } | null {
  const m = /\[\s*(-?[\d.]+(?:e-?\d+)?)[dDfF]?\s*,\s*(-?[\d.]+(?:e-?\d+)?)[dDfF]?\s*,\s*(-?[\d.]+(?:e-?\d+)?)[dDfF]?\s*\]/i.exec(text)
  if (!m) return null
  const [x, y, z] = [Number(m[1]), Number(m[2]), Number(m[3])]
  return [x, y, z].every(Number.isFinite) ? { x, y, z } : null
}

export function parseDimension(text: string): string {
  const m = /"?(minecraft:[a-z_]+|[a-z0-9_.-]+:[a-z0-9_/.-]+)"?\s*$/.exec(text.trim())
  return m ? m[1]!.replace(/^minecraft:/, '') : 'overworld'
}

/** Fragt alle Spieler nacheinander ab; ein einzelner Fehler lässt die anderen stehen. */
export async function readPositions(names: string[], cmd: (c: string) => Promise<string>): Promise<PlayerPos[]> {
  const out: PlayerPos[] = []
  for (const name of names.slice(0, 50)) {
    if (!/^[\w.]{1,32}$/.test(name)) continue // keine Befehlseinschleusung über seltsame Namen
    try {
      const pos = parsePos(await cmd(`data get entity ${name} Pos`))
      if (!pos) continue
      let dim = 'overworld'
      try { dim = parseDimension(await cmd(`data get entity ${name} Dimension`)) } catch { /* Standard */ }
      out.push({ name, ...pos, dim })
    } catch { /* Spieler weg oder Server beschäftigt */ }
  }
  return out
}
