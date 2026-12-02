import { describe, expect, it } from 'vitest'
import { interpret } from './nlCommand'

const S = [{ id: 'a', name: 'Survival', status: 'running' }, { id: 'b', name: 'Creative', status: 'stopped' }]
const k = (t: string, sel: string | null = null) => interpret(t, S, sel)?.action

describe('Befehle in normaler Sprache', () => {
  it('Server starten/stoppen/neu starten/sichern mit Name im Satz', () => {
    expect(k('starte Creative')).toEqual({ kind: 'start', id: 'b' })
    expect(k('Server Survival stoppen')).toEqual({ kind: 'stop', id: 'a' })
    expect(k('survival neustart')).toEqual({ kind: 'restart', id: 'a' })
    expect(k('mach ein backup von creative')).toEqual({ kind: 'backup', id: 'b' })
  })
  it('ohne Namen gilt der gewählte, sonst der einzige laufende Server', () => {
    expect(k('stoppe', 'b')).toEqual({ kind: 'stop', id: 'b' })
    expect(k('stoppe')).toEqual({ kind: 'stop', id: 'a' })
  })
  it('Spieler und Spielbefehle', () => {
    expect(k('bann Max')).toEqual({ kind: 'player', id: 'a', action: 'ban', name: 'Max' })
    expect(k('kick Hans auf Survival')).toEqual({ kind: 'player', id: 'a', action: 'kick', name: 'Hans' })
    expect(k('gib op Anna')).toEqual({ kind: 'player', id: 'a', action: 'op', name: 'Anna' })
    expect(k('sag allen Hallo zusammen')).toEqual({ kind: 'command', id: 'a', command: 'say Hallo zusammen' })
    expect(k('mach es Tag')).toEqual({ kind: 'command', id: 'a', command: 'time set day' })
    expect(k('wetter klar')).toEqual({ kind: 'command', id: 'a', command: 'weather clear' })
  })
  it('Unklares wird NICHT geraten', () => {
    expect(interpret('bla bla was auch immer', S, null)).toBeNull()
    expect(interpret('ab', S, null)).toBeNull()
    expect(interpret('stoppe', [...S, { id: 'c', name: 'Dritter', status: 'stopped' }].map((s) => ({ ...s, status: 'stopped' })), null)).toBeNull()
  })
  it('Namen mit Sonderzeichen werden abgelehnt (keine Befehlseinschleusung)', () => {
    expect(interpret('kick Max;stop', S, null)).toBeNull()
  })
})
