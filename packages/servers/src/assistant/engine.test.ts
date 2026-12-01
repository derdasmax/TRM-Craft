import { describe, expect, it } from 'vitest'
import { BUILTIN_DB, ErrorDetector, parseErrorDb } from './engine'

const det = new ErrorDetector()

describe('Fehlerdatenbank', () => {
  it('enthält mindestens 80 Fehler in allen geforderten Bereichen', () => {
    expect(BUILTIN_DB.entries.length).toBeGreaterThanOrEqual(80)
    const cats = new Set(BUILTIN_DB.entries.map((e) => e.category))
    for (const c of ['java', 'net', 'mods', 'plugins', 'world', 'start', 'player', 'app']) expect(cats.has(c as never)).toBe(true)
  })
  it('jeder Eintrag hat Erklärung, Ursache, Schritte, Muster und ein Beispiel', () => {
    for (const e of BUILTIN_DB.entries) {
      expect(e.title.length, e.id).toBeGreaterThan(5); expect(e.explain.length, e.id).toBeGreaterThan(15); expect(e.cause.length, e.id).toBeGreaterThan(8)
      expect(e.steps.length, e.id).toBeGreaterThan(0); expect(e.patterns.length, e.id).toBeGreaterThan(0); expect(e.sample.length, e.id).toBeGreaterThan(10)
    }
  })
  it('alle Muster sind gültig und gefährliche Muster (verschachtelte Wiederholung) fehlen', () => {
    for (const e of BUILTIN_DB.entries) for (const p of e.patterns) { expect(() => new RegExp(p, 'i'), e.id).not.toThrow(); expect(/\([^)]*[+*]\)[+*]/.test(p), `${e.id}: ${p}`).toBe(false) }
  })
  it.each(BUILTIN_DB.entries.map((e) => [e.id, e] as const))('erkennt das Beispiel für „%s“', (id, e) => {
    const found = det.detect(e.sample.split('\n')).map((m) => m.def.id)
    expect(found, `Beispiel von ${id} wird nicht erkannt: ${e.sample}`).toContain(id)
  })
  it('läuft schnell: 5000 Zeilen in unter 1,5 Sekunden', () => {
    const lines = Array.from({ length: 5000 }, (_, i) => `[12:00:${String(i % 60).padStart(2, '0')}] [Server thread/INFO]: Steve${i} issued server command: /say hello ${'x'.repeat(i % 80)}`)
    const t = Date.now(); det.detect(lines); expect(Date.now() - t).toBeLessThan(1500)
  })
  it('macht keinen Alarm bei normalem Betrieb', () => {
    const lines = ['[12:00:01] [Server thread/INFO]: Starting minecraft server version 1.21.4', '[12:00:02] [Server thread/INFO]: Done (3.2s)! For help, type "help"', '[12:00:05] [Server thread/INFO]: Steve joined the game', '[12:00:06] [Server thread/INFO]: <Steve> hallo', '[12:00:07] [Server thread/INFO]: Steve left the game']
    expect(det.detect(lines)).toEqual([])
  })
})

describe('Erkennung mit Werten', () => {
  it('liest Modname und Abhängigkeit aus Fabric-Fehlern und füllt die Texte', () => {
    const [m] = det.detect(["Mod 'Sodium Extra' (sodium-extra) 0.5.4 requires version 0.5.0 or later of sodium, which is missing!"])
    expect(m!.def.id).toBe('mod-missing-dep-fabric')
    const p = det.toProblem(m!, 's1')
    expect(p.params).toMatchObject({ mod: 'Sodium Extra', dep: 'sodium' })
    expect(p.explain).toContain('Sodium Extra'); expect(p.explain).toContain('sodium')
    expect(p.fix).toMatchObject({ kind: 'install-dependency', label: '„sodium“ installieren' })
  })
  it('findet die Client-Mod über den Hinweis weiter oben im Log', () => {
    const lines = ["Could not execute entrypoint stage 'main' due to errors, provided by 'sodium'!", 'java.lang.NoClassDefFoundError: net/minecraft/client/gui/screens/Screen']
    const ms = det.detect(lines)
    const client = ms.find((m) => m.def.id === 'mod-client-only')!
    expect(client.params.mod).toBe('sodium')
  })
  it('rechnet die Java-Version aus der Klassenversion (und zeigt sie im Text)', () => {
    const [m] = det.detect(['java.lang.UnsupportedClassVersionError: x has been compiled by a more recent version of the Java Runtime (class file version 65.0), this version of the Java Runtime only recognizes class file versions up to 61.0'])
    expect(m!.params.need).toBe('65.0')
  })
  it('entfernt ANSI-Farbcodes vor dem Suchen', () => {
    expect(det.detect(['\x1b[31m[12:00:01 ERROR]: java.lang.OutOfMemoryError: Java heap space\x1b[0m']).map((m) => m.def.id)).toContain('java-oom-heap')
  })
  it('allgemeine Treffer treten zurück, wenn es eine genaue Ursache gibt', () => {
    const ids = det.detect(['---- Minecraft Crash Report ----', 'java.lang.OutOfMemoryError: Java heap space']).map((m) => m.def.id)
    expect(ids).toContain('java-oom-heap'); expect(ids).not.toContain('crash-generic')
    expect(det.detect(['---- Minecraft Crash Report ----']).map((m) => m.def.id)).toContain('crash-generic')
  })
  it('der Fehlercode tritt hinter einem Crash-Report zurück', () => {
    const ids = det.detect(['[12:00:01 INFO]: ---- Minecraft Crash Report ----', '[TRM-Craft] Der Server wurde beendet (Code 1).']).map((m) => m.def.id)
    expect(ids).toContain('crash-generic'); expect(ids).not.toContain('exit-code')
  })
  it('sortiert die schlimmsten Probleme zuerst', () => {
    const ms = det.detect(["[12:00:01 INFO]: Steve lost connection: Timed out", 'java.io.IOException: No space left on device'])
    expect(ms[0]!.def.severity).toBe('critical')
  })
})

describe('Aktualisierte Datenbank', () => {
  it('nimmt nur gültige und vollständige Dateien an', () => {
    const good = { version: '1.1.0', date: 'x', entries: BUILTIN_DB.entries }
    expect(parseErrorDb(good)?.version).toBe('1.1.0')
    expect(parseErrorDb({ version: '1', entries: [] })).toBeNull()
    expect(parseErrorDb(null)).toBeNull()
    expect(parseErrorDb({ ...good, entries: [...BUILTIN_DB.entries, { id: 'x', title: 'x', patterns: ['('], steps: [] }] })).toBeNull()
    expect(parseErrorDb({ ...good, entries: [...BUILTIN_DB.entries, { id: 'y', title: 'y', patterns: ['(a+)+$'], steps: [] }] })).toBeNull()
  })
})
