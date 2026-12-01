import { existsSync, readdirSync, unlinkSync } from 'node:fs'
import { join } from 'node:path'
import type { InstalledMod, Problem, ServerRecord } from '@trm/core'

/** Alles, was die Lösungen vom Rest der App brauchen. In Tests durch Attrappen ersetzbar. */
export interface FixerDeps {
  recordOf: (id: string) => ServerRecord
  status: (id: string) => string
  update: (id: string, patch: Partial<Pick<ServerRecord, 'ramMb' | 'jvmPreset' | 'port'>>) => unknown
  setProperties: (id: string, v: Record<string, string>) => void
  serverDir: (id: string) => string
  fixJava: (id: string, major?: number) => Promise<number>
  javaRepair: () => number
  restart: (id: string) => Promise<void>
  systemMemory: () => { totalMb: number; freeMb: number }
  findFreePort: (from: number, udp: boolean, taken: number[]) => Promise<number>
  usedPorts: () => number[]
  installed: (id: string) => InstalledMod[]
  toggle: (id: string, file: string, enabled: boolean) => void
  searchMod: (id: string, query: string) => Promise<{ id: string; source: 'modrinth'; slug?: string; title: string }[]>
  installMod: (id: string, source: 'modrinth', projectId: string) => Promise<unknown>
  addFirewall: (id: string) => Promise<void>
  openExternal: (url: string) => void
  startDoctor: (id: string) => void
}

export interface FixResult { ok: boolean; message: string }
const norm = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, '')

/** Aus „65.0“ (Klassenformat) oder „21“ die Java-Hauptversion machen. */
export function javaMajorFrom(need?: string): number | undefined {
  if (!need) return undefined
  const n = parseFloat(need)
  if (!Number.isFinite(n)) return undefined
  return n >= 45 ? Math.round(n) - 44 : Math.round(n)
}

/** Findet die Datei einer Mod anhand des Namens, der Datei oder der ID aus der Fehlermeldung. */
export function findModFile(list: InstalledMod[], hint?: string): InstalledMod | undefined {
  if (!hint) return undefined
  const h = norm(hint)
  if (h.length < 3) return undefined
  return list.find((m) => m.enabled && [m.file, m.title ?? '', m.projectId ?? ''].some((x) => { const n = norm(x); return n === h || n.includes(h) || (n.length >= 4 && h.includes(n)) }))
}

/** Führt die Lösung eines Problems aus. Nur Lösungen, die etwas ändern; Navigation übernimmt die Oberfläche. */
export async function applyFix(p: Problem, d: FixerDeps): Promise<FixResult> {
  const id = p.serverId
  const a = p.fix?.args ?? {}
  const kind = p.fix?.kind
  const rec = () => d.recordOf(id)
  switch (kind) {
    case 'install-java': {
      const major = await d.fixJava(id, javaMajorFrom(a.need))
      return { ok: true, message: `Java ${major} ist installiert und für diesen Server eingestellt. Starte den Server neu.` }
    }
    case 'reinstall-java': {
      if (d.status(id) !== 'stopped' && d.status(id) !== 'crashed') return { ok: false, message: 'Stoppe den Server zuerst.' }
      d.javaRepair()
      const major = await d.fixJava(id)
      return { ok: true, message: `Java ${major} wurde neu geladen. Starte den Server neu.` }
    }
    case 'disable-mod': {
      const m = findModFile(d.installed(id), a.mod ?? a.file ?? a.plugin)
      if (!m) return { ok: false, message: 'Die betroffene Datei konnte nicht sicher zugeordnet werden. Öffne den Mod-Bereich oder starte den Mod-Doktor.' }
      d.toggle(id, m.file, false)
      return { ok: true, message: `„${m.title ?? m.file}“ wurde deaktiviert (im Mod-Bereich wieder einschaltbar). Starte den Server neu.` }
    }
    case 'install-dependency': {
      const dep = a.dep
      if (!dep) return { ok: false, message: 'Es ist nicht erkennbar, welche Abhängigkeit fehlt.' }
      const hits = await d.searchMod(id, dep)
      const pick = hits.find((h) => norm(h.slug ?? '') === norm(dep) || norm(h.title) === norm(dep)) ?? hits[0]
      if (!pick) return { ok: false, message: `„${dep}“ wurde bei Modrinth nicht gefunden. Suche sie im Mod-Bereich oder lade sie von Hand.` }
      await d.installMod(id, pick.source, pick.id)
      return { ok: true, message: `„${pick.title}“ wurde installiert. Starte den Server neu.` }
    }
    case 'change-port': {
      const r = rec(); const udp = r.edition === 'bedrock'
      const next = await d.findFreePort(r.port + 1, udp, d.usedPorts().filter((x) => x !== r.port))
      d.update(id, { port: next })
      return { ok: true, message: `Der Server nutzt jetzt Port ${next}. Gib Freunden die neue Adresse und passe ggf. Portfreigabe/Firewall an.` }
    }
    case 'raise-ram': {
      const r = rec(); const { totalMb } = d.systemMemory()
      const next = Math.floor(Math.min(r.ramMb * 1.5, totalMb * 0.75) / 512) * 512
      if (next <= r.ramMb) return { ok: false, message: `Mehr RAM ist nicht möglich: Der PC hat ${(totalMb / 1024).toFixed(0)} GB, bereits ${(r.ramMb / 1024).toFixed(1)} GB sind zugeteilt. Entferne Mods oder senke die Sichtweite.` }
      d.update(id, { ramMb: next })
      return { ok: true, message: `RAM auf ${(next / 1024).toFixed(1)} GB erhöht. Starte den Server neu.` }
    }
    case 'lower-ram': {
      const r = rec(); const { totalMb } = d.systemMemory()
      const next = Math.max(1024, Math.floor(Math.min(r.ramMb * 0.7, totalMb * 0.6) / 512) * 512)
      d.update(id, { ramMb: next })
      return { ok: true, message: `RAM auf ${(next / 1024).toFixed(1)} GB gesenkt. Starte den Server neu.` }
    }
    case 'reset-jvm': d.update(id, { jvmPreset: 'none' }); return { ok: true, message: 'Die Start-Optimierung wurde ausgeschaltet. Starte den Server neu.' }
    case 'firewall': await d.addFirewall(id); return { ok: true, message: 'Die Firewall-Regel wurde angelegt.' }
    case 'remove-lock': {
      if (d.status(id) !== 'stopped' && d.status(id) !== 'crashed') return { ok: false, message: 'Stoppe den Server zuerst: Sonst würdest du die Sperre eines laufenden Servers entfernen.' }
      const dir = d.serverDir(id); let n = 0
      for (const w of existsSync(dir) ? readdirSync(dir) : []) { const f = join(dir, w, 'session.lock'); if (existsSync(f)) { try { unlinkSync(f); n++ } catch { /* in Benutzung */ } } }
      return n ? { ok: true, message: `${n} Sperrdatei${n > 1 ? 'en' : ''} entfernt. Starte den Server neu.` } : { ok: false, message: 'Es wurde keine Sperrdatei gefunden oder sie ist noch in Benutzung. Beende alle Java-Prozesse im Task-Manager.' }
    }
    case 'eula': d.openExternal('https://aka.ms/MinecraftEULA'); return { ok: true, message: 'Die EULA-Seite wurde geöffnet. Stimme in den Server-Einstellungen zu, wenn du einverstanden bist. TRM-Craft stimmt nie automatisch zu.' }
    case 'set-property': {
      if (!a.key || a.value === undefined) return { ok: false, message: 'Einstellung unbekannt.' }
      d.setProperties(id, { [a.key]: a.value }); return { ok: true, message: `${a.key} wurde auf ${a.value} gesetzt. Starte den Server neu.` }
    }
    case 'restart': await d.restart(id); return { ok: true, message: 'Der Server wird neu gestartet.' }
    case 'mod-doctor': d.startDoctor(id); return { ok: true, message: 'Der Mod-Doktor läuft. Du siehst den Fortschritt unter „Probleme“.' }
    default: return { ok: false, message: 'Dafür gibt es keine automatische Lösung. Folge den Schritten in den Details.' }
  }
}

/** Lösungen, die immer ungefährlich und leicht rückgängig zu machen sind (für „Automatisch beheben: immer“). */
export const SAFE_AUTO = new Set(['install-java', 'reinstall-java', 'raise-ram', 'lower-ram', 'reset-jvm', 'set-property', 'remove-lock'])
