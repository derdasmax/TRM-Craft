import { homedir, userInfo } from 'node:os'

/**
 * Entfernt persönliche Daten aus einem Text, bevor er geteilt wird (Fehlerbericht, KI-Anfrage):
 * Benutzername und Pfade, IP-Adressen, E-Mail-Adressen, lange Schlüssel/Tokens, Passwörter, Discord-Webhooks.
 */
export function sanitizeText(text: string, extra: { home?: string; user?: string } = {}): string {
  let t = text
  const home = extra.home ?? homedir()
  const user = extra.user ?? (() => { try { return userInfo().username } catch { return '' } })()
  if (home && home.length > 3) t = t.split(home).join('<Benutzerordner>').split(home.replace(/\\/g, '/')).join('<Benutzerordner>')
  t = t.replace(/([A-Za-z]:[\\/]Users[\\/])[^\\/\s"']+/gi, '$1<Benutzer>').replace(/(\/(?:home|Users)\/)[^/\s"']+/g, '$1<Benutzer>')
  if (user && user.length > 2) t = t.replace(new RegExp(`\\b${user.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\b`, 'gi'), '<Benutzer>')
  t = t.replace(/https:\/\/discord(?:app)?\.com\/api\/webhooks\/\S+/gi, '<Discord-Webhook>')
  t = t.replace(/\b[\w.+-]+@[\w-]+\.[\w.-]+\b/g, '<E-Mail>')
  t = t.replace(/\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)\b/g, (ip) => (/^(?:127\.|0\.|255\.)/.test(ip) ? ip : '<IP>'))
  t = t.replace(/\b(?:[0-9a-f]{1,4}:){4,7}[0-9a-f]{1,4}\b/gi, '<IPv6>')
  t = t.replace(/(rcon\.password|password|passwort|secret(?:_key)?|token|api[-_ ]?key|authorization|agent-key)\s*[=:]\s*\S+/gi, '$1=<geheim>')
  t = t.replace(/\b[A-Za-z0-9_-]{32,}\b/g, '<geheim>')
  return t
}

export interface ReportInput {
  server: { name: string; loader: string; mcVersion: string; ramMb: number; javaMajor?: number }
  appVersion: string
  os: string
  problem?: { title: string; explain: string }
  lines: string[]
  mods?: { file: string; enabled: boolean; version?: string }[]
}

/** Fehlerbericht zum Weitergeben (Foren, Discord, Entwickler): Log, Mod-Liste, Versionen, ohne private Daten. */
export function buildReport(i: ReportInput): string {
  const head = [
    '=== TRM-Craft Fehlerbericht ===',
    `App: ${i.appVersion}   System: ${i.os}`,
    `Server: ${i.server.loader} ${i.server.mcVersion}, RAM ${(i.server.ramMb / 1024).toFixed(1)} GB, Java ${i.server.javaMajor ?? '?'}`,
    i.problem ? `Erkannt: ${i.problem.title}\n${i.problem.explain}` : 'Erkannt: unbekannter Fehler',
  ]
  const mods = i.mods?.length ? ['', `--- Mods/Plugins (${i.mods.length}) ---`, ...i.mods.map((m) => `${m.enabled ? '+' : '-'} ${m.file}${m.version ? ` (${m.version})` : ''}`)] : []
  const log = ['', '--- Log (letzte Zeilen) ---', ...i.lines.slice(-150)]
  return sanitizeText([...head, ...mods, ...log].join('\n'))
}
