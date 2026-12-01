import { describe, expect, it } from 'vitest'
import { computeHealth } from './health'

const NOW = 2_000_000_000_000
const ok = { running: true, crashed: false, tps: 19.9, ramPercent: 50, problems: [], lastBackupAt: NOW - 3600_000, backupsKeep: 10, now: NOW }
describe('Gesundheitsampel', () => {
  it('grün bei gutem Zustand, mit Begründung', () => { const h = computeHealth(ok); expect(h.level).toBe('green'); expect(h.reasons.map((r) => r.text).join(' ')).toMatch(/TPS gut.*Backup/s) })
  it('gelb bei niedrigen TPS, vollem RAM oder altem Backup', () => {
    expect(computeHealth({ ...ok, tps: 15 }).level).toBe('yellow')
    expect(computeHealth({ ...ok, ramPercent: 90 }).level).toBe('yellow')
    expect(computeHealth({ ...ok, lastBackupAt: NOW - 10 * 86_400_000 }).reasons.some((r) => /10 Tage/.test(r.text))).toBe(true)
    expect(computeHealth({ ...ok, backupsKeep: 0 }).level).toBe('yellow')
    expect(computeHealth({ ...ok, lastBackupAt: null }).level).toBe('yellow')
  })
  it('rot bei Absturz, sehr niedrigen TPS, vollem RAM oder offenen Fehlern', () => {
    expect(computeHealth({ ...ok, running: false, crashed: true }).level).toBe('red')
    expect(computeHealth({ ...ok, tps: 8 }).level).toBe('red')
    expect(computeHealth({ ...ok, ramPercent: 98 }).level).toBe('red')
    const h = computeHealth({ ...ok, problems: [{ severity: 'error', status: 'open', title: 'Port ist schon belegt' }] }); expect(h.level).toBe('red'); expect(h.reasons[0]!.text).toContain('Port ist schon belegt')
  })
  it('behobene und ignorierte Probleme zählen nicht', () => expect(computeHealth({ ...ok, problems: [{ severity: 'critical', status: 'fixed', title: 'x' }, { severity: 'error', status: 'ignored', title: 'y' }] }).level).toBe('green'))
  it('gestoppter, unauffälliger Server ist grau statt grün', () => expect(computeHealth({ ...ok, running: false, tps: undefined, ramPercent: undefined }).level).toBe('grey'))
})
