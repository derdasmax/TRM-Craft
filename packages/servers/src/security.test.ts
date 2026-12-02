import archiver from 'archiver'
import { createWriteStream, existsSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { applyRules, BUNDLED_RULES, curseFingerprint, decide, listQuarantine, lookupOrigins, quarantineFile, releaseFile, SecurityService, sha1File } from './security'

const dir = mkdtempSync(join(tmpdir(), 'trm-sec-'))
async function jar(name: string, files: Record<string, string | Buffer>): Promise<string> {
  const p = join(dir, name)
  await new Promise<void>((res, rej) => { const out = createWriteStream(p); const z = archiver('zip'); out.on('close', res); z.on('error', rej); z.pipe(out); for (const [n, c] of Object.entries(files)) z.append(typeof c === 'string' ? Buffer.from(c, 'latin1') : c, { name: n }); void z.finalize() })
  return p
}
const cls = (...s: string[]) => `\xCA\xFE\xBA\xBE${s.map((x) => `\x01${x}\x00`).join('')}`
const modrinth = (known: Record<string, { project_id: string; version_number: string }>) => (async () => ({ ok: true, status: 200, json: async () => known })) as never
const offline = (async () => { throw new Error('offline') }) as never
const svc = (f: unknown = offline) => new SecurityService({ fetchImpl: f as never })

describe('Mod-Sicherheitscheck: Regeln', () => {
  it('hat eingebaute Regeln für Spuren von Schadsoftware, Datendiebstahl und Nachladen', () => {
    const ids = BUNDLED_RULES.rules.map((r) => r.id)
    for (const id of ['fractureiser', 'discord-token-theft', 'browser-data-theft', 'download-and-run', 'persistence', 'log4j']) expect(ids).toContain(id)
  })
  it('erkennt eine präparierte Testdatei mit fractureiser-Spuren als gefährlich (rot)', async () => {
    const p = await jar('boese.jar', { 'a/Main.class': cls('java/lang/Object', 'Microsoft Edge\\libWebGL64.jar', '85.217.144.130'), 'plugin.yml': 'name: x' })
    const [v] = await svc().check([p])
    expect(v!.verdict).toBe('red'); expect(v!.summary).toMatch(/fractureiser/); expect(v!.findings[0]!.critical).toBe(true)
  })
  it('erkennt Discord-Token-Diebstahl und Download-und-Ausführen', async () => {
    const t = await jar('token.jar', { 'T.class': cls('discord', 'Local Storage', 'leveldb') })
    const d = await jar('dl.jar', { 'D.class': cls('java/net/URL', 'openStream', 'java/lang/ProcessBuilder', 'powershell', 'x.exe') })
    const [a, b] = await svc().check([t, d])
    expect(a!.verdict).toBe('red'); expect(b!.verdict).toBe('red'); expect(b!.findings.map((f) => f.id)).toContain('download-and-run')
  })
  it('eine harmlose Datei unbekannter Herkunft ist gelb, nicht rot', async () => {
    const p = await jar('plugin.jar', { 'Main.class': cls('org/bukkit/plugin/java/JavaPlugin', 'hello'), 'plugin.yml': 'name: x' })
    const [v] = await svc().check([p])
    expect(v!.verdict).toBe('yellow'); expect(v!.summary).toMatch(/Unbekannte Herkunft/); expect(v!.origin.kind).toBe('unbekannt')
  })
  it('eine bekannte Modrinth-Mod ist grün, auch mit Update-Prüfung über das Internet', async () => {
    const p = await jar('lithium.jar', { 'L.class': cls('java/net/URL', 'openConnection', 'fabric.mod.json'), 'fabric.mod.json': '{}' })
    const h = sha1File(p)
    const [v] = await svc(modrinth({ [h]: { project_id: 'gvQqBUqZ', version_number: '0.12.0' } })).check([p])
    expect(v!.verdict).toBe('green'); expect(v!.origin).toMatchObject({ kind: 'modrinth', projectId: 'gvQqBUqZ', version: '0.12.0' }); expect(v!.summary).toMatch(/Bekannt \(Modrinth, Version 0.12.0\)/)
  })
  it('auch eine „bekannte“ Datei mit kritischer Spur bleibt rot', async () => {
    const p = await jar('fake.jar', { 'A.class': cls('files-8ie.pages.dev') })
    const [v] = await svc(modrinth({ [sha1File(p)]: { project_id: 'x', version_number: '1' } })).check([p])
    expect(v!.verdict).toBe('red')
  })
  it('meldet eine alte Log4j-Version als Sicherheitslücke (gelb) mit Lösung', async () => {
    const p = await jar('old.jar', { 'META-INF/maven/org.apache.logging.log4j/log4j-core/pom.properties': 'version=2.14.1\n', 'X.class': cls('x') })
    const [v] = await svc().check([p]); expect(v!.findings.map((f) => f.id)).toContain('log4j'); expect(v!.verdict).toBe('yellow'); expect(v!.summary).toMatch(/Log4j/)
    const ok = await jar('new.jar', { 'META-INF/maven/org.apache.logging.log4j/log4j-core/pom.properties': 'version=2.17.1\n' })
    expect((await svc().check([ok]))[0]!.findings.map((f) => f.id)).not.toContain('log4j')
  })
  it('eine beschädigte Datei ist gelb mit klarem Hinweis (kein Fehlalarm als Schadsoftware, keine Quarantäne)', async () => {
    const p = join(dir, 'kaputt.jar'); writeFileSync(p, 'das ist kein zip')
    const v = (await svc().check([p]))[0]!; expect(v.verdict).toBe('yellow'); expect(v.summary).toMatch(/beschädigt/)
  })
  it('freigegebene Dateien werden nicht mehr als rot gezeigt (aber als gelb)', async () => {
    const p = await jar('frei.jar', { 'A.class': cls('files-8ie.pages.dev') })
    const [v] = await svc().check([p], { allowed: new Set([sha1File(p)]) }); expect(v!.verdict).toBe('yellow'); expect(v!.allowed).toBe(true)
  })
  it('einzelne schwache Funde allein machen nichts rot (Discord-Webhook, PowerShell)', () => {
    const f = applyRules({ names: [], text: 'discord.com/api/webhooks powershell', classCount: 1, shortClasses: 0 }, BUNDLED_RULES.rules)
    expect(decide(f, { kind: 'unbekannt' }).verdict).toBe('yellow')
  })
})

describe('Herkunft und Quarantäne', () => {
  it('ohne Internet bleibt die Herkunft „unbekannt“ (kein Absturz)', async () => { expect((await lookupOrigins([{ sha1: 'a'.repeat(40) }], { fetchImpl: offline })).size).toBe(0) })
  it('CurseForge-Fingerprint ignoriert Leerraum und ist stabil', () => {
    expect(curseFingerprint(Buffer.from('hello world'))).toBe(curseFingerprint(Buffer.from('hello\n  world\t')))
    expect(curseFingerprint(Buffer.from('abc'))).not.toBe(curseFingerprint(Buffer.from('abd'))); expect(Number.isInteger(curseFingerprint(Buffer.from('x')))).toBe(true)
  })
  it('CurseForge wird nur mit Schlüssel gefragt', async () => {
    let asked = 0
    const f = (async (u: string) => { if (u.includes('curseforge')) { asked++; return { ok: true, json: async () => ({ data: { exactMatches: [{ id: 7, file: { fileFingerprint: curseFingerprint(Buffer.from('xyz')), displayName: 'Mod 1.0' } }] } }) } } return { ok: true, json: async () => ({}) } }) as never
    expect((await lookupOrigins([{ sha1: 's1', buf: Buffer.from('xyz') }], { fetchImpl: f })).size).toBe(0); expect(asked).toBe(0)
    const m = await lookupOrigins([{ sha1: 's1', buf: Buffer.from('xyz') }], { fetchImpl: f, curseKey: () => 'k' }); expect(asked).toBe(1); expect(m.get('s1')).toMatchObject({ kind: 'curseforge', projectId: '7' })
  })
  it('Quarantäne verschiebt die Datei aus dem Mod-Ordner und gibt sie auf Wunsch zurück', () => {
    const sd = mkdtempSync(join(tmpdir(), 'trm-q-')); mkdirSync(join(sd, 'mods')); const f = join(sd, 'mods', 'x.jar'); writeFileSync(f, 'x')
    quarantineFile(sd, f); expect(existsSync(f)).toBe(false); expect(listQuarantine(sd)).toEqual(['x.jar'])
    releaseFile(sd, 'x.jar', join(sd, 'mods')); expect(existsSync(f)).toBe(true); expect(listQuarantine(sd)).toEqual([])
    expect(() => releaseFile(sd, 'nix.jar', join(sd, 'mods'))).toThrow(/Quarantäne/)
  })
  it('Regeln sind per Update erneuerbar; ungültige werden abgelehnt', async () => {
    const s = svc(); const dirf = mkdtempSync(join(tmpdir(), 'trm-rules-'))
    const s2 = new SecurityService({ fetchImpl: offline, rulesFile: join(dirf, 'rules.json') })
    const good = { ...BUNDLED_RULES, version: '1.1.0', rules: [...BUNDLED_RULES.rules, { id: 'neu', title: 'Neu', detail: 'x', weight: 9, critical: true, anyOf: ['NEUE_SPUR_X'] }] }
    const mk = (b: unknown) => (async () => ({ ok: true, status: 200, json: async () => b })) as never
    expect((await s2.updateRules(mk(good))).updated).toBe(true)
    const p = await jar('neu.jar', { 'A.class': cls('NEUE_SPUR_X') }); expect((await s2.check([p]))[0]!.verdict).toBe('red')
    expect((await new SecurityService({ fetchImpl: offline, rulesFile: join(dirf, 'rules.json') }).check([p]))[0]!.verdict).toBe('red') // bleibt nach Neustart
    await expect(s.updateRules(mk({ version: '9', rules: [] }))).rejects.toThrow(/ungültig/)
    await expect(s.updateRules(mk({ ...good, version: '9', rules: [...good.rules, { id: 'x', title: 'x', weight: 1, regex: '(a+)+$' }] }))).rejects.toThrow(/ungültig/)
    expect((await s.updateRules(mk(BUNDLED_RULES))).updated).toBe(false)
  })
})
