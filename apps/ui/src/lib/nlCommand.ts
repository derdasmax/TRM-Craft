/**
 * Befehle in normaler Sprache („starte Survival“, „sag allen Hallo“, „mach es Tag“, „bann Max“).
 * Regelbasiert und komplett offline: Es wird nur ausgeführt, was eindeutig erkannt wurde – die Palette zeigt vorher, was passiert.
 */
export interface NlServer { id: string; name: string; status: string }
export type NlAction =
  | { kind: 'start'; id: string }
  | { kind: 'stop'; id: string }
  | { kind: 'restart'; id: string }
  | { kind: 'backup'; id: string }
  | { kind: 'command'; id: string; command: string }
  | { kind: 'player'; id: string; action: 'kick' | 'ban' | 'pardon' | 'op' | 'deop' | 'whitelistAdd' | 'whitelistRemove'; name: string }
export interface NlResult { action: NlAction; label: string }

const NAME = /^[\w.]{1,32}$/

/** Findet den gemeinten Server: Name im Satz, sonst der gewählte, sonst der einzige laufende/vorhandene. */
export function pickServer(text: string, servers: NlServer[], selected?: string | null): NlServer | null {
  const low = text.toLowerCase()
  const named = servers.filter((s) => low.includes(s.name.toLowerCase())).sort((a, b) => b.name.length - a.name.length)
  if (named[0]) return named[0]
  const sel = servers.find((s) => s.id === selected); if (sel) return sel
  const running = servers.filter((s) => s.status === 'running'); if (running.length === 1) return running[0]!
  return servers.length === 1 ? servers[0]! : null
}

const strip = (text: string, server: NlServer) => text.replace(new RegExp(server.name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'ig'), ' ').replace(/\b(server|den|die|das|dem|bitte|mal|auf)\b/gi, ' ').replace(/\s+/g, ' ').trim()

export function interpret(input: string, servers: NlServer[], selected?: string | null): NlResult | null {
  const text = input.trim().replace(/[.!?]+$/, '')
  if (text.length < 3) return null
  const low = text.toLowerCase()
  const srv = pickServer(text, servers, selected)
  if (!srv) return null
  const rest = strip(text, srv)
  const first = rest.split(' ')[0]?.toLowerCase() ?? ''
  const arg = rest.split(' ').slice(1).join(' ').trim()
  const word = (re: RegExp) => re.test(first)

  if (word(/^(start|starte|starten|hochfahren|an|wecke?)$/)) return { action: { kind: 'start', id: srv.id }, label: `„${srv.name}“ starten` }
  if (word(/^(stop|stoppe|stoppen|herunterfahren|aus|ausschalten|beende)$/)) return { action: { kind: 'stop', id: srv.id }, label: `„${srv.name}“ stoppen` }
  if (word(/^(restart|neustart|neustarten|restarte|starte)$/) || /neu\s?start/.test(low)) return { action: { kind: 'restart', id: srv.id }, label: `„${srv.name}“ neu starten` }
  if (word(/^(backup|sicherung|sichere|sichern)$/) || /\b(backup|sicherung)\b/.test(low)) return { action: { kind: 'backup', id: srv.id }, label: `Backup von „${srv.name}“ erstellen` }

  const m = (re: RegExp) => re.exec(text)
  const say = m(/^(?:sag|sage|say|schreib|schreibe|ankündigen|kündige an)\s+(?:allen\s+)?(.+)$/i)
  if (say && !/[\r\n]/.test(say[1]!)) return { action: { kind: 'command', id: srv.id, command: `say ${say[1]!.replace(new RegExp(srv.name, 'ig'), '').trim()}` }, label: `Allen sagen: „${say[1]!.trim()}“` }

  if (/\b(tag|day)\b/.test(low) && /\b(mach|setze?|zeit|make|set|es)\b/.test(low)) return { action: { kind: 'command', id: srv.id, command: 'time set day' }, label: 'Zeit auf Tag stellen' }
  if (/\b(nacht|night)\b/.test(low) && /\b(mach|setze?|zeit|make|set|es)\b/.test(low)) return { action: { kind: 'command', id: srv.id, command: 'time set night' }, label: 'Zeit auf Nacht stellen' }
  if (/\b(sonne|klar|clear|sonnig)\b/.test(low) && /\b(wetter|weather|mach|setze?)\b/.test(low)) return { action: { kind: 'command', id: srv.id, command: 'weather clear' }, label: 'Wetter: klar' }
  if (/\b(regen|rain)\b/.test(low) && /\b(wetter|weather|mach|setze?)\b/.test(low)) return { action: { kind: 'command', id: srv.id, command: 'weather rain' }, label: 'Wetter: Regen' }

  const pl: [RegExp, 'kick' | 'ban' | 'pardon' | 'op' | 'deop' | 'whitelistAdd' | 'whitelistRemove', string][] = [
    [/^(?:kick|kicke|werfe?)\s+(\S+)/i, 'kick', 'rauswerfen'],
    [/^(?:ban|banne|bann|sperre?)\s+(\S+)/i, 'ban', 'bannen'],
    [/^(?:entbanne?|entsperre?|pardon|unban)\s+(\S+)/i, 'pardon', 'entbannen'],
    [/^(?:deop|entziehe?\s+op)\s+(\S+)/i, 'deop', 'OP entziehen'],
    [/^(?:op|gib\s+op|mach)\s+(\S+?)(?:\s+(?:zum\s+)?op)?$/i, 'op', 'zum OP machen'],
    [/^(?:whitelist|erlaube|lass)\s+(?:add\s+)?(\S+)(?:\s+(?:rein|zu))?$/i, 'whitelistAdd', 'zur Whitelist hinzufügen'],
  ]
  for (const [re, action, verb] of pl) {
    const r = re.exec(rest)
    if (r && NAME.test(r[1]!)) return { action: { kind: 'player', id: srv.id, action, name: r[1]! }, label: `${r[1]} ${verb}` }
  }
  void arg
  return null
}
