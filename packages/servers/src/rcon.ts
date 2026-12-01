import { randomBytes } from 'node:crypto'
import { connect, type Socket } from 'node:net'

/** Zufälliges RCON-Passwort (nur für diesen Start des Servers). */
export const rconPassword = () => randomBytes(18).toString('base64url')

const AUTH = 3
const EXEC = 2

function packet(id: number, type: number, body: string): Buffer {
  const b = Buffer.from(body, 'utf8')
  const out = Buffer.alloc(14 + b.length)
  out.writeInt32LE(10 + b.length, 0)
  out.writeInt32LE(id, 4)
  out.writeInt32LE(type, 8)
  b.copy(out, 12)
  return out
}

/** Liest vollständige Pakete aus einem Datenstrom. */
export class PacketReader {
  private buf = Buffer.alloc(0)
  push(chunk: Buffer): { id: number; type: number; body: string }[] {
    this.buf = Buffer.concat([this.buf, chunk])
    const out: { id: number; type: number; body: string }[] = []
    while (this.buf.length >= 4) {
      const len = this.buf.readInt32LE(0)
      if (len < 10 || len > 8192) { this.buf = Buffer.alloc(0); throw new Error('Ungültige RCON-Antwort.') }
      if (this.buf.length < 4 + len) break
      out.push({ id: this.buf.readInt32LE(4), type: this.buf.readInt32LE(8), body: this.buf.subarray(12, 4 + len - 2).toString('utf8') })
      this.buf = this.buf.subarray(4 + len)
    }
    return out
  }
}

/**
 * Führt EINEN Befehl über RCON aus (Verbindung, Anmeldung, Befehl, Trennen). Nur für 127.0.0.1.
 * Wirft bei Zeitüberschreitung, falschem Passwort oder Verbindungsfehler.
 */
export function rconCommand(port: number, password: string, command: string, timeoutMs = 4000): Promise<string> {
  return new Promise((resolve, reject) => {
    const sock: Socket = connect({ host: '127.0.0.1', port })
    const reader = new PacketReader()
    let stage: 'auth' | 'exec' = 'auth'
    const timer = setTimeout(() => done(new Error('RCON: Zeitüberschreitung')), timeoutMs)
    function done(err?: Error, value = '') {
      clearTimeout(timer)
      sock.destroy()
      err ? reject(err) : resolve(value)
    }
    sock.on('error', (e) => done(e))
    sock.on('close', () => done(new Error('RCON: Verbindung beendet')))
    sock.on('connect', () => sock.write(packet(1, AUTH, password)))
    sock.on('data', (d) => {
      let pkts
      try { pkts = reader.push(d) } catch (e) { return done(e as Error) }
      for (const p of pkts) {
        if (stage === 'auth') {
          // Antwort auf die Anmeldung: Typ 2. Kennung -1 = falsches Passwort, sonst unsere Kennung. (Manche Server senden vorher ein leeres Typ-0-Paket.)
          if (p.type === 2 && p.id === -1) return done(new Error('RCON: falsches Passwort'))
          if (p.type === 2 && p.id === 1) { stage = 'exec'; sock.write(packet(2, EXEC, command)) }
        } else if (p.id === 2) return done(undefined, p.body)
      }
    })
  })
}
