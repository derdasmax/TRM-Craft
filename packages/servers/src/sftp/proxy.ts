/**
 * PROXY-Protokoll (v1 Text und v2 binär): Ein Tunnel-Agent wie playit meldet damit die ECHTE Adresse des Absenders.
 * Ohne das sähe der Server hinter dem Tunnel jeden Zugriff als 127.0.0.1.
 */
const V2_SIG = Buffer.from([0x0d, 0x0a, 0x0d, 0x0a, 0x00, 0x0d, 0x0a, 0x51, 0x55, 0x49, 0x54, 0x0a])

export type ProxyResult = { ip: string | null; consumed: number } | 'need-more' | null

export function isLoopback(ip: string): boolean {
  return ip === '::1' || ip === '127.0.0.1' || ip.startsWith('::ffff:127.') || ip.startsWith('127.')
}

/** Liest den Kopf. `null` = kein PROXY-Kopf, `'need-more'` = Kopf unvollständig. */
export function parseProxyHeader(buf: Buffer): ProxyResult {
  if (buf.length >= 6 && buf.subarray(0, 6).toString('latin1') === 'PROXY ') {
    const end = buf.indexOf('\r\n')
    if (end < 0) return buf.length > 107 ? null : 'need-more'
    const parts = buf.subarray(0, end).toString('latin1').split(' ')
    const ip = parts[1] === 'TCP4' || parts[1] === 'TCP6' ? parts[2] ?? null : null
    return { ip: ip && /^[0-9a-fA-F:.]+$/.test(ip) ? ip : null, consumed: end + 2 }
  }
  if (buf.length >= 12 && buf.subarray(0, 12).equals(V2_SIG)) {
    if (buf.length < 16) return 'need-more'
    const len = buf.readUInt16BE(14)
    if (buf.length < 16 + len) return 'need-more'
    const cmd = buf[12]! & 0x0f
    const fam = buf[13]! >> 4
    let ip: string | null = null
    if (cmd === 1 && fam === 1 && len >= 12) ip = [...buf.subarray(16, 20)].join('.')
    if (cmd === 1 && fam === 2 && len >= 36) ip = Array.from({ length: 8 }, (_, i) => buf.readUInt16BE(16 + i * 2).toString(16)).join(':')
    return { ip, consumed: 16 + len }
  }
  // Könnte der Anfang eines PROXY-Kopfes sein? Dann auf mehr Daten warten.
  if (buf.length < 12 && (buf.toString('latin1') === 'PROXY '.slice(0, buf.length) || V2_SIG.subarray(0, buf.length).equals(buf))) return 'need-more'
  return null
}
