import { promises as fs } from 'node:fs'
import { join, posix } from 'node:path'

/** Ein Server-Ordner, den ein Benutzer sehen darf. */
export interface VfsGrant { id: string; slug: string; name: string; dir: string; write: boolean }

/** Ordnername für einen Server im SFTP-Wurzelverzeichnis (eindeutig, ohne Sonderzeichen). */
export function slugify(name: string): string {
  return name.normalize('NFKD').replace(/[^\w.-]+/g, '-').replace(/^[-.]+|-+$/g, '').slice(0, 40) || 'server'
}

/** Vergibt eindeutige Ordnernamen. Bei gleichen Namen wird die Server-ID angehängt. */
export function buildGrants(list: { id: string; name: string; dir: string; write: boolean }[]): VfsGrant[] {
  const used = new Map<string, number>()
  for (const g of list) used.set(slugify(g.name), (used.get(slugify(g.name)) ?? 0) + 1)
  return list.map((g) => ({ ...g, slug: (used.get(slugify(g.name)) ?? 0) > 1 ? `${slugify(g.name)}-${g.id}` : slugify(g.name) }))
}

export type Target = { kind: 'root' } | { kind: 'server'; grant: VfsGrant; rel: string; abs: string }

// Zeichen, die unter Windows in Dateinamen verboten sind oder Umwege erlauben (Alternate Data Streams „datei:strom“).
const BAD_SEGMENT = /[:*?"<>|\0]/

/**
 * Übersetzt einen SFTP-Pfad (z. B. „/Survival/plugins/x.jar“) in einen Ort im Server-Ordner.
 * Der Pfad wird rein textlich bereinigt („..“ kann das virtuelle Wurzelverzeichnis nie verlassen).
 * Gibt `null` zurück bei unbekanntem Server oder unzulässigen Zeichen.
 */
export function parseVirtual(grants: VfsGrant[], input: string): Target | null {
  if (typeof input !== 'string' || input.includes('\0') || input.includes('\\')) return null
  const segments = posix.normalize('/' + input).split('/').filter(Boolean)
  if (segments.length === 0) return { kind: 'root' }
  const grant = grants.find((g) => g.slug === segments[0])
  if (!grant) return null
  const rest = segments.slice(1)
  for (const s of rest) if (BAD_SEGMENT.test(s) || /[. ]$/.test(s)) return null
  return { kind: 'server', grant, rel: rest.join('/'), abs: join(grant.dir, ...rest) }
}

/** Gibt den bereinigten virtuellen Pfad zurück („/a/../b“ wird zu „/b“). */
export function normalizeVirtual(input: string): string {
  return posix.normalize('/' + String(input).replace(/\\/g, '/'))
}

/**
 * Prüft Schritt für Schritt, ob auf dem Weg zum Ziel ein Symlink oder eine Junction liegt. Solche Wege werden komplett abgelehnt:
 * Ein Benutzer darf so nie aus seinem Server-Ordner herauskommen, auch nicht über ins Leere zeigende Verknüpfungen.
 */
export async function isInsideSafe(grant: VfsGrant, rel: string): Promise<boolean> {
  let cur = grant.dir
  for (const seg of rel.split('/').filter(Boolean)) {
    cur = join(cur, seg)
    try {
      if ((await fs.lstat(cur)).isSymbolicLink()) return false
    } catch (e) {
      if ((e as NodeJS.ErrnoException).code === 'ENOENT') return true // ab hier existiert nichts mehr, also auch keine Verknüpfung
      return false
    }
  }
  return true
}
