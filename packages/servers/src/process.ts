import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process'
import { EventEmitter } from 'node:events'
import { StringDecoder } from 'node:string_decoder'
import type { ServerStatus } from '@trm/core'

export interface LaunchSpec {
  command: string
  args: string[]
  cwd: string
  env?: NodeJS.ProcessEnv
}

export type LogEvent =
  | { type: 'done' }
  | { type: 'join'; name: string }
  | { type: 'leave'; name: string }

// Farb- und Steuercodes entfernen, bevor eine Zeile ausgewertet wird (ANSI von der Konsole, „§e“ aus Spielernachrichten).
// eslint-disable-next-line no-control-regex
const ANSI = /\x1b\[[0-9;?]*[ -/]*[@-~]/g
const SECTION = /§[0-9a-fk-orx]/gi
export const cleanLine = (s: string) => s.replace(ANSI, '').replace(SECTION, '').replace(/\0/g, '').trim()

/**
 * Schneidet das Präfix ab und liefert nur die Meldung. Bekannte Formate:
 *  Vanilla/Forge/NeoForge/Fabric:  [12:00:01] [Server thread/INFO] [quelle]: Meldung
 *  Paper/Spigot (neu):             [12:00:01 INFO]: Meldung
 *  Fabric/Quilt (mit Quelle):      [12:00:01] [Server thread/INFO] (Minecraft) Meldung
 *  Bedrock Dedicated:              [2025-01-01 12:00:01:000 INFO] Meldung
 */
export function messageOf(line: string): string {
  let m = /^\[[^\]]*\](?:\s*\[[^\]]*\])*:\s?(.*)$/.exec(line)
  if (m) return m[1]!.trim()
  m = /^\[[^\]]*\](?:\s*\[[^\]]*\])*\s*\([^)]*\)\s*:?\s*(.*)$/.exec(line)
  if (m) return m[1]!.trim()
  m = /^\d{1,2}:\d{2}:\d{2}\s+\[[A-Za-z]+\]\s*(.*)$/.exec(line) // BungeeCord/Waterfall: „12:00:00 [INFO] …“
  if (m) return m[1]!.trim()
  m = /^\[[^\]]*\]\s+(.*)$/.exec(line)
  return (m ? m[1]! : line).trim()
}

// Namen: Java 3–16 Zeichen, Floodgate/Geyser mit Präfix (z. B. „.“) bis 32 Zeichen, Bedrock-Gamertags mit Leerzeichen.
const VALID_NAME = /^[^<>:\[\]()/\\"'`]{1,32}$/
const DONE = /^Done \([\d.,]+s\)!|^Listening on \/|^Server started\.?$/
const JOIN = /^(.+?) joined the game\.?$/
const LEAVE = /^(.+?) left the game\.?$/
const B_JOIN = /^Player (?:connected|Spawned): (.+?),? xuid:/
const B_LEAVE = /^Player disconnected: (.+?),? xuid:/

/** Erkennt wichtige Ereignisse in einer Minecraft-Logzeile. */
export function parseLogLine(raw: string): LogEvent | null {
  const msg = messageOf(cleanLine(raw))
  if (DONE.test(msg)) return { type: 'done' }
  const ok = (n: string) => VALID_NAME.test(n.trim()) ? n.trim() : null
  let m = JOIN.exec(msg); let n = m && ok(m[1]!); if (n) return { type: 'join', name: n }
  m = LEAVE.exec(msg); n = m && ok(m[1]!); if (n) return { type: 'leave', name: n }
  m = B_JOIN.exec(msg); n = m && ok(m[1]!); if (n) return { type: 'join', name: n }
  m = B_LEAVE.exec(msg); n = m && ok(m[1]!); if (n) return { type: 'leave', name: n }
  return null
}

/**
 * Wertet die Antwort auf `list` aus (Java über RCON, Bedrock über die Konsole):
 * „There are 2 of a max of 20 players online: A, B“ und „There are 2/20 players online:“ mit Namen in der nächsten Zeile.
 */
export function parseListOutput(text: string): { online: number; names: string[] } | null {
  const t = cleanLine(text)
  const m = /There are (\d+)(?: of a max(?: of)? |\/)(\d+) players online:?\s*([\s\S]*)$/i.exec(t)
  if (!m) return null
  const names = m[3]!.split(/,\s*|\r?\n/).map((x) => x.trim()).filter((x) => x && VALID_NAME.test(x))
  return { online: Number(m[1]), names }
}

export interface ExitInfo {
  code: number | null
  signal: NodeJS.Signals | null
  crashed: boolean
}

interface Events {
  status: [ServerStatus]
  line: [string]
  players: [string[]]
  exit: [ExitInfo]
}

export class ServerProcess extends EventEmitter<Events> {
  status: ServerStatus = 'stopped'
  startedAt: number | null = null
  readonly players = new Set<string>()
  private child: ChildProcessWithoutNullStreams | null = null
  private expectedStop = false
  private buf = ''

  get pid(): number | undefined {
    return this.child?.pid
  }

  private setStatus(s: ServerStatus) {
    if (this.status === s) return
    this.status = s
    this.emit('status', s)
  }

  start(spec: LaunchSpec): void {
    if (this.child) throw new Error('Server läuft bereits.')
    this.expectedStop = false
    this.players.clear()
    this.buf = ''
    this.setStatus('starting')
    const child = spawn(spec.command, spec.args, { cwd: spec.cwd, env: spec.env ?? process.env, windowsHide: true })
    this.child = child
    this.startedAt = Date.now()
    // Ein Mehrbyte-Zeichen darf an der Grenze zweier Datenblöcke nicht zerstört werden: je Strom ein Dekoder.
    const out = new StringDecoder('utf8'); const err = new StringDecoder('utf8')
    child.stdout.on('data', (d: Buffer) => this.onData(out.write(d)))
    child.stderr.on('data', (d: Buffer) => this.onData(err.write(d)))
    child.stdin.on('error', () => {})
    child.once('error', (e) => {
      this.emit('line', `[TRM-Craft] Start fehlgeschlagen: ${e.message}`)
      this.finish(null, null)
    })
    child.once('close', (code, signal) => this.finish(code, signal))
  }

  private onData(chunk: string) {
    this.buf += chunk
    const parts = this.buf.split(/\r?\n/)
    this.buf = parts.pop() ?? ''
    for (const line of parts) this.handleLine(line)
  }

  private handleLine(line: string) {
    this.emit('line', line)
    const ev = parseLogLine(line)
    if (!ev) return
    if (ev.type === 'done') this.setStatus('running')
    else if (ev.type === 'join') { this.lastPlayerEventAt = Date.now(); if (!this.players.has(ev.name)) { this.players.add(ev.name); this.emit('players', [...this.players]) } }
    else { this.lastPlayerEventAt = Date.now(); if (this.players.delete(ev.name)) this.emit('players', [...this.players]) }
  }

  /** Letzter Join/Leave aus dem Log (Zeitpunkt): Ein Abgleich direkt danach würde sonst frische Änderungen überschreiben. */
  lastPlayerEventAt = 0

  /** Setzt die Spielerliste auf den abgefragten Stand (RCON/`list`) und meldet Änderungen. */
  setPlayers(names: string[]): boolean {
    const next = new Set(names)
    if (next.size === this.players.size && [...next].every((n) => this.players.has(n))) return false
    this.players.clear()
    for (const n of next) this.players.add(n)
    this.emit('players', [...this.players])
    return true
  }

  private finish(code: number | null, signal: NodeJS.Signals | null) {
    if (this.buf) this.handleLine(this.buf)
    this.buf = ''
    this.child = null
    this.startedAt = null
    const crashed = !this.expectedStop && code !== 0
    this.players.clear()
    this.emit('players', [])
    this.setStatus(crashed ? 'crashed' : 'stopped')
    this.emit('exit', { code, signal, crashed })
  }

  send(command: string): void {
    // Zeilenumbrüche würden mehrere Befehle einschleusen.
    if (/[\r\n]/.test(command)) throw new Error('Ungültiger Befehl.')
    if (!this.child || this.status === 'stopped' || this.status === 'crashed') throw new Error('Server läuft nicht.')
    this.child.stdin.write(`${command}\n`)
  }

  /** Sauberes Stoppen über den "stop"-Befehl, danach hartes Beenden nach Zeitüberschreitung. */
  stop(timeoutMs = 30_000): Promise<void> {
    const child = this.child
    if (!child) return Promise.resolve()
    this.expectedStop = true
    this.setStatus('stopping')
    return new Promise((resolve) => {
      const t = setTimeout(() => child.kill('SIGKILL'), timeoutMs)
      child.once('close', () => (clearTimeout(t), resolve()))
      try {
        child.stdin.write('stop\n')
      } catch {
        child.kill('SIGKILL')
      }
    })
  }

  kill(): Promise<void> {
    const child = this.child
    if (!child) return Promise.resolve()
    this.expectedStop = true
    return new Promise((resolve) => {
      child.once('close', () => resolve())
      child.kill('SIGKILL')
    })
  }
}
