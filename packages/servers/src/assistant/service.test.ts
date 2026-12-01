import { mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import type { Problem } from '@trm/core'
import { buildReport, sanitizeText } from './report'
import { explainWithAi } from './ai'
import { preflight } from './preflight'
import { BUILTIN_DB } from './engine'
import { ProblemService } from './service'

function mk(now = { t: 1_000_000 }) {
  const dir = mkdtempSync(join(tmpdir(), 'trm-prob-'))
  const changed: string[] = []; const fresh: Problem[] = []
  const s = new ProblemService({ fileFor: (sc) => join(dir, `${sc}.json`), dbFile: join(dir, 'db.json'), emitChanged: (sc) => changed.push(sc), emitNew: (p) => fresh.push(p), now: () => now.t })
  return { s, dir, changed, fresh, now }
}
const PORT = ['[12:00:01] [Server thread/WARN]: **** FAILED TO BIND TO PORT!']

describe('ProblemService', () => {
  it('meldet einen neuen Fehler einmal und speichert ihn', () => {
    const { s, fresh, dir } = mk()
    expect(s.feed('a', PORT)).toHaveLength(1)
    expect(s.feed('a', PORT)).toHaveLength(0)
    expect(fresh).toHaveLength(1); expect(s.openCount('a')).toBe(1)
    const again = new ProblemService({ fileFor: (sc) => join(dir, `${sc}.json`), dbFile: join(dir, 'db.json'), emitChanged: () => {}, emitNew: () => {} })
    expect(again.list('a')[0]).toMatchObject({ defId: 'port-in-use', status: 'open' })
  })
  it('„behoben“ und „ignoriert“ wirken: Ignoriertes bleibt still, Behobenes öffnet sich bei Wiederkehr', () => {
    const t = { t: 1_000_000 }; const { s, fresh } = mk(t)
    s.feed('a', PORT); const key = s.list('a')[0]!.key
    s.setStatus('a', key, 'fixed'); t.t += 10_000
    expect(s.feed('a', PORT)).toHaveLength(1); expect(s.list('a')[0]!.status).toBe('open'); expect(s.list('a')[0]!.count).toBe(2)
    s.setStatus('a', key, 'ignored'); t.t += 10_000
    expect(s.feed('a', PORT)).toHaveLength(0); expect(fresh).toHaveLength(2)
  })
  it('Zusammenhangszeilen lösen keinen zweiten Fund aus (Behobenes bleibt behoben)', () => {
    const t = { t: 1_000_000 }; const { s } = mk(t)
    s.feed('a', PORT); const key = s.list('a')[0]!.key; s.setStatus('a', key, 'fixed'); t.t += 60_000
    expect(s.feed('a', [...PORT, 'Etwas anderes'], 1)).toHaveLength(0)
    expect(s.list('a')[0]!.status).toBe('fixed')
  })
  it('trennt die Server voneinander', () => {
    const { s } = mk(); s.feed('a', PORT)
    expect(s.list('b')).toEqual([])
  })
  it('lädt eine neuere Datenbank, prüft sie und lehnt Ungültiges ab', async () => {
    const { s } = mk()
    expect(s.dbInfo()).toMatchObject({ source: 'eingebaut', count: BUILTIN_DB.entries.length })
    const mkFetch = (body: unknown, ok = true) => (async () => ({ ok, status: ok ? 200 : 500, json: async () => body })) as never
    const neu = { ...BUILTIN_DB, version: '1.1.0', entries: [...BUILTIN_DB.entries, { id: 'neu-1', category: 'start', title: 'Neuer Fehler', severity: 'error', patterns: ['NEUER_TESTFEHLER'], explain: 'Ein neuer Fehler aus der Datenbank.', cause: 'Test', steps: ['x'], sample: 'NEUER_TESTFEHLER' }] }
    const r = await s.updateDb(mkFetch(neu))
    expect(r.updated).toBe(true); expect(r.info).toMatchObject({ version: '1.1.0', source: 'aktualisiert' })
    expect(s.feed('a', ['NEUER_TESTFEHLER'])[0]?.defId).toBe('neu-1') // neue Fehler wirken sofort, ohne App-Update
    expect((await s.updateDb(mkFetch(neu))).updated).toBe(false)
    await expect(s.updateDb(mkFetch({ version: '9', entries: [] }))).rejects.toThrow(/ungültig/)
    await expect(s.updateDb(mkFetch({}, false))).rejects.toThrow(/nicht geladen/)
  })
})

describe('Fehlerbericht ohne private Daten', () => {
  it('entfernt Benutzername, Pfade, IPs, Mail, Schlüssel und Passwörter', () => {
    const raw = 'C:\\Users\\Maxim\\AppData\\x\\server.log user maxim joined from 84.130.12.9 (lokal 192.168.2.188, 127.0.0.1) mail a.b@c.de rcon.password=abc123XYZ token: ' + 'A'.repeat(40) + ' https://discord.com/api/webhooks/123/abcDEF'
    const t = sanitizeText(raw, { home: 'C:\\Users\\Maxim', user: 'Maxim' })
    for (const bad of ['Maxim', '84.130.12.9', '192.168.2.188', 'a.b@c.de', 'abc123XYZ', 'AAAAAAAAAAAAAAAA', 'webhooks/123']) expect(t, bad).not.toContain(bad)
    expect(t).toContain('127.0.0.1')
  })
  it('enthält Versionen, Mod-Liste und Log', () => {
    const r = buildReport({ server: { name: 's', loader: 'fabric', mcVersion: '1.21.4', ramMb: 4096, javaMajor: 21 }, appVersion: '1.0.0', os: 'win32', lines: ['a', 'b'], mods: [{ file: 'x.jar', enabled: true }, { file: 'y.jar', enabled: false }] })
    expect(r).toContain('fabric 1.21.4'); expect(r).toContain('+ x.jar'); expect(r).toContain('- y.jar'); expect(r).toContain('Java 21')
  })
})

describe('Optionale KI-Erklärung', () => {
  it('schickt nur bereinigte Logs und gibt die Antwort zurück', async () => {
    let body = ''
    const f = (async (_u: string, init: { body: string; headers: Record<string, string> }) => { body = init.body; expect(init.headers['x-api-key']).toBe('k'); return { ok: true, status: 200, json: async () => ({ content: [{ type: 'text', text: 'Erklärung' }] }) } }) as never
    expect(await explainWithAi(['Fehler bei 84.130.12.9 für user@mail.de'], 'k', f)).toBe('Erklärung')
    expect(body).not.toContain('84.130.12.9'); expect(body).not.toContain('user@mail.de')
  })
  it('meldet Fehler verständlich', async () => {
    await expect(explainWithAi(['x'], '')).rejects.toThrow(/Schlüssel/)
    await expect(explainWithAi(['x'], 'k', (async () => ({ ok: false, status: 401, json: async () => ({}) })) as never)).rejects.toThrow(/abgelehnt/)
  })
})

describe('Vorab-Prüfung', () => {
  const base = { running: false, ramMb: 4096, totalMb: 16384, freeMb: 8000, eulaAccepted: true, proxy: false, portFree: true, port: 25565, dir: '.', freeDiskGb: 100 }
  it('meldet nichts bei gutem Zustand', () => expect(preflight(base)).toEqual([]))
  it('warnt vor EULA, Port, RAM und Speicherplatz', () => {
    const ids = preflight({ ...base, eulaAccepted: false, portFree: false, ramMb: 15000, freeMb: 2000, freeDiskGb: 0.4 }).map((w) => w.id)
    expect(ids).toEqual(expect.arrayContaining(['eula', 'port', 'ram-high', 'ram-free', 'disk']))
  })
  it('Proxys brauchen keine EULA', () => expect(preflight({ ...base, eulaAccepted: false, proxy: true })).toEqual([]))
})
void writeFileSync
