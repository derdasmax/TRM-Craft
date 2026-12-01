import { isLoopback } from './proxy'

/** Sperrt Anmelder nach zu vielen Fehlversuchen: 5 Fehler (je IP oder je Benutzername) = 15 Minuten Sperre. */
export class LoginGuard {
  private fails = new Map<string, { n: number; until: number; last: number }>()
  constructor(private readonly now: () => number = Date.now, private readonly max = 5, private readonly lockMs = 15 * 60_000) {}

  /** Hinter einem Tunnel ohne PROXY-Kopf sehen alle Absender wie 127.0.0.1 aus: Dann zählt nur der Benutzername, sonst wären alle für alle gesperrt. */
  private keys(ip: string, user: string) { return isLoopback(ip) ? [`user:${user.toLowerCase()}`] : [`ip:${ip}`, `user:${user.toLowerCase()}`] }

  /** Verbleibende Sperrzeit in ms (0 = nicht gesperrt). */
  lockedFor(ip: string, user: string): number {
    const t = this.now()
    return Math.max(0, ...this.keys(ip, user).map((k) => Math.max(0, (this.fails.get(k)?.until ?? 0) - t)))
  }

  fail(ip: string, user: string): void {
    const t = this.now()
    for (const k of this.keys(ip, user)) {
      const e = this.fails.get(k) ?? { n: 0, until: 0, last: t }
      if (e.until && e.until <= t) { e.n = 0; e.until = 0 }
      e.n++; e.last = t
      if (e.n >= this.max) e.until = t + this.lockMs
      this.fails.set(k, e)
    }
    if (this.fails.size > 2000) for (const [k, v] of this.fails) if (t - v.last > this.lockMs) this.fails.delete(k)
  }

  /** Erfolgreiche Anmeldung setzt nur den Zähler dieses Benutzers an dieser IP zurück. */
  success(ip: string, user: string): void { for (const k of this.keys(ip, user)) this.fails.delete(k) }
}
