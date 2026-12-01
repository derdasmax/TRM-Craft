import { release } from 'node:os'
import type { DoctorState, Problem, PreflightWarning, Settings } from '@trm/core'
import { buildReport, explainWithAi, isPortFree, isUdpPortFree, ModDoctor, preflight, type ModManager, type ServerManager } from '@trm/servers'
import { applyFix, SAFE_AUTO, type FixerDeps, type FixResult } from './fixer'
import type { SecretStore } from './secrets'

export interface AssistantDeps {
  servers: ServerManager
  mods: ModManager
  settings: () => Settings
  secrets: () => SecretStore
  fixer: FixerDeps
  appVersion: string
  emit: (event: 'problems.doctor' | 'problems.changed', payload: unknown) => void
  notify: (title: string, body: string) => void
  /** Nur für Tests: wie lange ein Probestart stabil laufen muss. */
  stableMs?: number
}

/** Verbindet den Fehler-Assistenten mit Einstellungen, Schlüsselspeicher und Oberfläche. */
export class AssistantHost {
  private doctors = new Map<string, ModDoctor>()
  constructor(private readonly d: AssistantDeps) {}

  list(serverId: string): Problem[] { return this.d.servers.problems.list(serverId) }

  counts(): Record<string, number> {
    const out: Record<string, number> = { _app: this.d.servers.problems.openCount('_app') }
    for (const v of this.d.servers.list()) out[v.id] = this.d.servers.problems.openCount(v.id)
    return out
  }

  private need(serverId: string, key: string): Problem {
    const p = this.d.servers.problems.get(serverId, key)
    if (!p) throw new Error('Dieses Problem gibt es nicht mehr.')
    return p
  }

  async fix(serverId: string, key: string): Promise<FixResult> {
    const p = this.need(serverId, key)
    try {
      const r = await applyFix(p, this.d.fixer)
      if (r.ok && p.fix?.kind !== 'mod-doctor') this.d.servers.problems.setStatus(serverId, key, 'fixed')
      return r
    } catch (e) { return { ok: false, message: e instanceof Error ? e.message : String(e) } }
  }

  ignore(serverId: string, key: string): void { this.d.servers.problems.setStatus(serverId, key, 'ignored') }
  resolve(serverId: string, key: string): void { this.d.servers.problems.setStatus(serverId, key, 'fixed') }

  /** Wird bei jedem neu erkannten Problem aufgerufen: Benachrichtigung und (nur wenn gewünscht) sichere Lösung automatisch. */
  onNew(p: Problem): void {
    const cfg = this.d.settings()
    if (p.serverId !== '_app' && (p.severity === 'error' || p.severity === 'critical') && cfg.notifications.desktop) {
      let name = p.serverId; try { name = this.d.servers.recordOf(p.serverId).name } catch { /* gelöscht */ }
      this.d.notify(`Problem bei „${name}“`, p.title)
    }
    if (cfg.assistant.autoFix === 'always' && p.fix && SAFE_AUTO.has(p.fix.kind)) void this.fix(p.serverId, p.key)
  }

  report(serverId: string, key?: string): string {
    const rec = this.d.servers.recordOf(serverId)
    const p = key ? this.d.servers.problems.get(serverId, key) : undefined
    const lines = this.d.servers.logs(serverId)
    let mods: { file: string; enabled: boolean; version?: string }[] = []
    try { mods = this.d.mods.installed(serverId).map((m) => ({ file: m.file, enabled: m.enabled, version: m.version })) } catch { /* kein Mod-Ordner */ }
    return buildReport({ server: { name: rec.name, loader: rec.loader, mcVersion: rec.mcVersion, ramMb: rec.ramMb, javaMajor: rec.javaMajor }, appVersion: this.d.appVersion, os: `Windows ${release()}`, lines, mods, problem: p && { title: p.title, explain: p.explain } })
  }

  async explainAi(serverId: string, key: string): Promise<string> {
    if (!this.d.settings().assistant.ai) throw new Error('Die KI-Erklärung ist ausgeschaltet (Einstellungen → Error-Assistent).')
    const k = this.d.secrets().get('anthropic')
    if (!k) throw new Error('Hinterlege zuerst deinen API-Schlüssel (Einstellungen → Error-Assistent).')
    const p = this.need(serverId, key)
    return explainWithAi([...this.d.servers.logs(serverId).slice(-80), ...p.evidence.map((e) => e.text)], k)
  }

  async preflight(serverId: string): Promise<PreflightWarning[]> {
    const r = this.d.servers.recordOf(serverId)
    const mem = this.d.fixer.systemMemory()
    const udp = r.edition === 'bedrock'
    return preflight({
      running: ['running', 'starting'].includes(this.d.servers.statusOf(serverId)), ramMb: r.ramMb, totalMb: mem.totalMb, freeMb: mem.freeMb,
      eulaAccepted: !!r.eulaAcceptedAt, proxy: r.loader === 'velocity' || r.loader === 'waterfall' || r.loader === 'bungeecord',
      portFree: udp ? await isUdpPortFree(r.port) : await isPortFree(r.port), port: r.port, dir: this.d.servers.serverDir(serverId),
    })
  }

  // ---------- Mod-Doktor ----------
  private doctorFor(id: string): ModDoctor {
    let doc = this.doctors.get(id)
    if (!doc) {
      const s = this.d.servers
      doc = new ModDoctor({
        list: async (sid) => this.d.mods.installed(sid).map((m) => ({ file: m.file, enabled: m.enabled })),
        toggle: async (sid, file, enabled) => this.d.mods.toggle(sid, file, enabled),
        stop: async (sid) => { if (['running', 'starting'].includes(s.statusOf(sid))) await s.stop(sid) },
        backup: async (sid) => { await s.backupCreate(sid, 'vor Mod-Doktor') },
        emit: (st) => this.d.emit('problems.doctor', st),
        tryStart: async (sid) => {
          await s.start(sid).catch(() => {})
          const t0 = Date.now()
          while (Date.now() - t0 < 180_000) {
            const st = s.statusOf(sid)
            if (st === 'crashed' || st === 'stopped') return 'crash'
            if (st === 'running') break
            await new Promise((r) => setTimeout(r, 500))
          }
          if (s.statusOf(sid) !== 'running') { await s.stop(sid).catch(() => {}); return 'crash' }
          // Läuft er stabil? Ein Absturz kurz nach dem Start zählt noch als Absturz.
          const stable = this.d.stableMs ?? 20_000
          const t1 = Date.now()
          while (Date.now() - t1 < stable) { if (s.statusOf(sid) !== 'running') return 'crash'; await new Promise((r) => setTimeout(r, 500)) }
          await s.stop(sid).catch(() => {})
          return 'ok'
        },
      })
      this.doctors.set(id, doc)
    }
    return doc
  }

  doctorStart(id: string): void { const doc = this.doctorFor(id); void doc.run(id) }
  doctor(id: string, action: 'start' | 'cancel' | 'undo'): DoctorState | Promise<DoctorState> {
    const doc = this.doctorFor(id)
    if (action === 'start') { void doc.run(id); return { ...doc.state, serverId: id, phase: 'backup', message: 'Wird gestartet …' } }
    if (action === 'cancel') { doc.cancel(); return doc.state }
    return doc.undo()
  }

  dbInfo() { return this.d.servers.problems.dbInfo() }
  dbUpdate() { return this.d.servers.problems.updateDb() }
}
