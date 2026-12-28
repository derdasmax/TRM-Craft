import { describe, expect, it } from 'vitest'
import { lineLevel, parseColored } from './mccolors'

describe('parseColored', () => {
  it('parst ANSI-Farben und Reset', () => {
    expect(parseColored('\x1b[31mRot\x1b[0m Normal')).toEqual([{ text: 'Rot', color: '#ff6b6b' }, { text: ' Normal' }])
  })
  it('parst Minecraft-§-Codes', () => {
    expect(parseColored('§aGrün§r!')).toEqual([{ text: 'Grün', color: '#55ff55' }, { text: '!' }])
    expect(parseColored('§lFett')).toEqual([{ text: 'Fett', bold: true }])
  })
  it('lässt normalen Text unverändert', () => expect(parseColored('hallo')).toEqual([{ text: 'hallo' }]))
})

describe('lineLevel', () => {
  it('erkennt Warnungen und Fehler', () => {
    expect(lineLevel('[12:00:00] [Server thread/WARN]: x')).toBe('warn')
    expect(lineLevel('[12:00:00] [Server thread/ERROR]: x')).toBe('error')
    expect(lineLevel('\tat net.minecraft.Foo.bar(Foo.java:1)')).toBe('error')
    expect(lineLevel('[12:00:00] [Server thread/INFO]: ok')).toBe('info')
  })
  it('kennt die Zeilen von Paper und Bedrock', () => {
    expect(lineLevel("[18:05:02 WARN]: Can't keep up!")).toBe('warn')
    expect(lineLevel('[18:07:03 ERROR]: Could not pass event')).toBe('error')
    expect(lineLevel('[2026-01-01 12:00:00:123 WARN] Auto-compaction')).toBe('warn')
    expect(lineLevel('[18:04:12 INFO]: ok')).toBe('info')
  })
  it('meldet gute eigene Nachrichten nicht als Fehler', () => {
    expect(lineLevel('[TRM-Craft] Automatisch behoben: Port frei')).toBe('info')
    expect(lineLevel('[TRM-Craft] Warnung: Die TPS liegen unter 15')).toBe('warn')
    expect(lineLevel('[TRM-Craft] Start fehlgeschlagen: x')).toBe('error')
  })
})
