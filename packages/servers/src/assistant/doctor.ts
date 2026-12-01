import type { DoctorState } from '@trm/core'

export interface DoctorDeps {
  /** Mods bzw. Plugins im Ordner mit ihrem Zustand. */
  list: (id: string) => Promise<{ file: string; enabled: boolean }[]>
  toggle: (id: string, file: string, enabled: boolean) => Promise<void>
  stop: (id: string) => Promise<void>
  /** Startet den Server und meldet, ob er stabil läuft („ok“) oder abstürzt („crash“). Stoppt ihn danach wieder. */
  tryStart: (id: string) => Promise<'ok' | 'crash'>
  /** Sicherung vor dem Eingriff. */
  backup: (id: string) => Promise<void>
  emit: (s: DoctorState) => void
}

/**
 * Mod-Doktor („Halbierungs-Modus“): Findet bei einem Absturz ohne klare Ursache die schuldige Mod.
 * Er sichert die Welt, schaltet immer die Hälfte der verdächtigen Mods ab, startet neu und grenzt so die Ursache ein.
 * Die Schuldige bleibt abgeschaltet, alle anderen sind danach wieder an. „Rückgängig“ stellt den Anfangszustand her.
 */
export class ModDoctor {
  private cancelled = false
  private original = new Map<string, boolean>()
  private id = ''
  state: DoctorState = { serverId: '', phase: 'idle', suspects: [], step: 0, message: '' }
  constructor(private readonly d: DoctorDeps) {}

  private set(p: Partial<DoctorState>) { this.state = { ...this.state, ...p }; this.d.emit(this.state) }
  cancel() { this.cancelled = true }

  async run(id: string): Promise<DoctorState> {
    this.id = id; this.cancelled = false
    this.set({ serverId: id, phase: 'backup', suspects: [], step: 0, culprit: undefined, message: 'Sicherung wird erstellt …' })
    try {
      await this.d.stop(id)
      const mods = await this.d.list(id)
      this.original = new Map(mods.map((m) => [m.file, m.enabled]))
      let suspects = mods.filter((m) => m.enabled).map((m) => m.file)
      if (suspects.length === 0) return this.set({ phase: 'failed', message: 'Es sind keine Mods oder Plugins aktiv. Die Ursache liegt woanders (Welt, Java, Einstellungen).' }), this.state
      await this.d.backup(id)
      this.set({ phase: 'testing', suspects, message: 'Prüfe, ob der Server mit allen Mods abstürzt …' })
      if ((await this.d.tryStart(id)) === 'ok') return this.set({ phase: 'done', message: 'Der Server läuft stabil. Es wurde kein Fehler reproduziert.', suspects: [] }), this.state
      let step = 0
      while (suspects.length > 1 && !this.cancelled) {
        step++
        const half = suspects.slice(0, Math.ceil(suspects.length / 2))
        const rest = suspects.slice(half.length)
        this.set({ step, suspects, message: `Test ${step}: ${half.length} von ${suspects.length} verdächtigen Mods werden abgeschaltet …` })
        for (const f of half) await this.d.toggle(id, f, false)
        const r = await this.d.tryStart(id)
        // Läuft er jetzt, steckt die Ursache in der abgeschalteten Hälfte, sonst in der übrigen. Die Hälfte wird danach wieder eingeschaltet.
        suspects = r === 'ok' ? half : rest
        for (const f of half) await this.d.toggle(id, f, true)
      }
      if (this.cancelled) { await this.restore(); return this.set({ phase: 'cancelled', message: 'Abgebrochen. Alle Mods sind wieder wie vorher.' }), this.state }
      const culprit = suspects[0]!
      this.set({ step: step + 1, suspects, message: `Bestätigung: „${culprit}“ wird allein abgeschaltet …` })
      await this.d.toggle(id, culprit, false)
      if ((await this.d.tryStart(id)) === 'ok') return this.set({ phase: 'done', culprit, suspects: [culprit], message: `Gefunden: „${culprit}“ verursacht den Absturz. Sie bleibt abgeschaltet, alle anderen Mods sind wieder an.` }), this.state
      await this.restore()
      return this.set({ phase: 'failed', suspects: [], message: 'Der Server stürzt auch ohne einzelne Mod ab: Vermutlich spielen mehrere Mods zusammen oder die Ursache liegt woanders. Alles ist wieder wie vorher.' }), this.state
    } catch (e) {
      await this.restore().catch(() => {})
      return this.set({ phase: 'failed', message: `Der Mod-Doktor wurde abgebrochen: ${e instanceof Error ? e.message : String(e)}. Alle Mods sind wieder wie vorher.` }), this.state
    }
  }

  /** Stellt den Zustand vor dem Mod-Doktor her („Rückgängig“). */
  async restore(): Promise<void> {
    for (const [file, enabled] of this.original) await this.d.toggle(this.id, file, enabled)
  }

  async undo(): Promise<DoctorState> {
    await this.restore()
    return this.set({ phase: 'cancelled', culprit: undefined, suspects: [], message: 'Rückgängig gemacht: Alle Mods sind wieder wie vor dem Mod-Doktor.' }), this.state
  }
}
