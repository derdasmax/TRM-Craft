import type { DiagCheck, ProblemFix } from '@trm/core'

export interface DiagDeps {
  freeDiskGb: () => number | null
  memory: () => { totalMb: number; freeMb: number }
  javaInstalled: () => { major: number }[]
  servers: () => { id: string; name: string; port: number; udp: boolean; running: boolean; javaMajor?: number; ramMb: number; eula: boolean; proxy: boolean }[]
  portFree: (port: number, udp: boolean) => Promise<boolean>
  internet: () => Promise<boolean>
  dataWritable: () => boolean
  tunnel: () => { status: string; error?: string }
  sftp: () => { enabled: boolean; running: boolean; port: number; error?: string }
  firewall: (id: string) => Promise<{ supported: boolean; rules: { present: boolean; port: number; protocol: string }[] } | null>
}

const fix = (kind: ProblemFix['kind'], label: string): ProblemFix => ({ kind, label })

/** Prüft Java, Speicherplatz, RAM, Ports, playit, SFTP, Firewall und Internet. Jeder Haken ist grün, gelb oder rot, mit Lösung. */
export async function runDiagnose(d: DiagDeps): Promise<DiagCheck[]> {
  const out: DiagCheck[] = []
  const add = (c: DiagCheck) => out.push(c)
  const disk = d.freeDiskGb()
  add(disk === null ? { id: 'disk', group: 'system', label: 'Speicherplatz', status: 'warn', detail: 'Konnte nicht gelesen werden.' }
    : disk < 2 ? { id: 'disk', group: 'system', label: 'Speicherplatz', status: 'fail', detail: `Nur ${disk.toFixed(1)} GB frei. Welten können nicht mehr gespeichert werden.`, fix: fix('open-cleaner', 'Speicher-Aufräumer öffnen') }
      : disk < 10 ? { id: 'disk', group: 'system', label: 'Speicherplatz', status: 'warn', detail: `${disk.toFixed(1)} GB frei: knapp. Unter 10 GB lohnt sich das Aufräumen.`, fix: fix('open-cleaner', 'Speicher-Aufräumer öffnen') }
        : { id: 'disk', group: 'system', label: 'Speicherplatz', status: 'ok', detail: `${disk.toFixed(0)} GB frei.` })
  const m = d.memory()
  add(m.freeMb < 1024 ? { id: 'ram', group: 'system', label: 'Arbeitsspeicher', status: 'warn', detail: `Nur ${(m.freeMb / 1024).toFixed(1)} GB von ${(m.totalMb / 1024).toFixed(0)} GB frei. Schließe andere Programme.` } : { id: 'ram', group: 'system', label: 'Arbeitsspeicher', status: 'ok', detail: `${(m.freeMb / 1024).toFixed(1)} GB von ${(m.totalMb / 1024).toFixed(0)} GB frei.` })
  add(d.dataWritable() ? { id: 'data', group: 'system', label: 'Datenordner', status: 'ok', detail: 'Schreibzugriff vorhanden.' } : { id: 'data', group: 'system', label: 'Datenordner', status: 'fail', detail: 'TRM-Craft darf in seinen Datenordner nicht schreiben (Virenprogramm oder Rechte).' })
  const inet = await d.internet()
  add(inet ? { id: 'internet', group: 'netzwerk', label: 'Internetverbindung', status: 'ok', detail: 'Mojang-Server sind erreichbar.' } : { id: 'internet', group: 'netzwerk', label: 'Internetverbindung', status: 'fail', detail: 'Kein Zugriff auf die Mojang-Server. Downloads und Anmeldung gehen nicht.' })
  const have = new Set(d.javaInstalled().map((j) => j.major))
  const servers = d.servers()
  const need = [...new Set(servers.map((s) => s.javaMajor).filter((x): x is number => !!x))]
  for (const n of need) add(have.has(n) ? { id: `java-${n}`, group: 'java', label: `Java ${n}`, status: 'ok', detail: 'Installiert.' } : { id: `java-${n}`, group: 'java', label: `Java ${n}`, status: 'warn', detail: 'Wird beim ersten Start geladen (ein paar Hundert MB).' })
  if (need.length === 0) add({ id: 'java', group: 'java', label: 'Java', status: 'ok', detail: 'Noch kein Server braucht Java.' })
  for (const s of servers) {
    const free = s.running || (await d.portFree(s.port, s.udp))
    add(free ? { id: `port-${s.id}`, group: 'server', label: `Port ${s.port} (${s.name})`, status: 'ok', detail: s.running ? 'Wird vom laufenden Server genutzt.' : 'Frei.' } : { id: `port-${s.id}`, group: 'server', label: `Port ${s.port} (${s.name})`, status: 'fail', detail: 'Belegt: ein anderes Programm oder ein zweiter Server nutzt ihn.', fix: fix('open-properties', 'Port ändern') })
    if (!s.proxy && !s.eula) add({ id: `eula-${s.id}`, group: 'server', label: `EULA (${s.name})`, status: 'fail', detail: 'Noch nicht akzeptiert: Der Server startet nicht.', fix: fix('open-properties', 'Server-Einstellungen öffnen') })
    if (s.ramMb > m.totalMb * 0.8) add({ id: `ramset-${s.id}`, group: 'server', label: `RAM-Zuteilung (${s.name})`, status: 'warn', detail: `${(s.ramMb / 1024).toFixed(1)} GB von ${(m.totalMb / 1024).toFixed(0)} GB: zu viel, Windows wird langsam.`, fix: fix('open-properties', 'RAM senken') })
    const fw = await d.firewall(s.id).catch(() => null)
    if (fw?.supported) add(fw.rules.length && fw.rules.every((r) => r.present) ? { id: `fw-${s.id}`, group: 'netzwerk', label: `Firewall (${s.name})`, status: 'ok', detail: 'Regeln sind angelegt.' } : { id: `fw-${s.id}`, group: 'netzwerk', label: `Firewall (${s.name})`, status: 'warn', detail: 'Es fehlen Firewall-Regeln. Nur nötig, wenn jemand von außen oder im Heimnetz beitreten soll.', fix: fix('open-network', 'Netzwerk öffnen') })
  }
  const t = d.tunnel()
  add(t.status === 'running' ? { id: 'playit', group: 'netzwerk', label: 'playit.gg', status: 'ok', detail: 'Agent verbunden.' } : t.status === 'error' ? { id: 'playit', group: 'netzwerk', label: 'playit.gg', status: 'fail', detail: t.error ?? 'Fehler beim Agenten.', fix: fix('open-network', 'Netzwerk öffnen') } : { id: 'playit', group: 'netzwerk', label: 'playit.gg', status: 'ok', detail: t.status === 'stopped' ? 'Aus (nicht nötig, wenn niemand von außen beitritt).' : 'Startet …' })
  const f = d.sftp()
  add(!f.enabled ? { id: 'sftp', group: 'netzwerk', label: 'SFTP', status: 'ok', detail: 'Aus.' } : f.running ? { id: 'sftp', group: 'netzwerk', label: 'SFTP', status: 'ok', detail: `Läuft auf Port ${f.port}.` } : { id: 'sftp', group: 'netzwerk', label: 'SFTP', status: 'fail', detail: f.error ?? 'Läuft nicht.', fix: fix('open-sftp', 'SFTP öffnen') })
  return out
}
