import { z } from 'zod'

export const AccentSchema = z.enum(['emerald', 'amber', 'violet', 'sky', 'rose'])
export type Accent = z.infer<typeof AccentSchema>

export const SettingsSchema = z.object({
  language: z.enum(['de', 'en']).default('de'),
  theme: z.enum(['dark', 'light', 'system']).default('dark'),
  accent: AccentSchema.default('emerald'),
  onboardingDone: z.boolean().default(false),
  runInBackground: z.boolean().default(true),
  /** Ruhige Darstellung: schaltet alle Dauer-Animationen und Übergänge aus (zum Eingrenzen von Flackern). */
  calmMode: z.boolean().default(false),
  /** Grafikbeschleunigung der App. Bei Darstellungsfehlern probeweise aus (Neustart nötig). */
  hardwareAcceleration: z.boolean().default(true),
  /** Eingebauter SFTP-Server. Standardmäßig aus. */
  sftp: z
    .object({
      enabled: z.boolean().default(false),
      port: z.number().int().min(1024).max(65535).default(2022),
      /** Welche Adresse in der App angezeigt wird: nur Heimnetz oder Tailscale. */
      access: z.enum(['local', 'tailscale']).default('local'),
    })
    .default({}),
  /** playit.gg: Zugang ohne Router-Einstellung. */
  playit: z
    .object({
      /** Agent startet mit der App und legt die benötigten Tunnel an. */
      enabled: z.boolean().default(false),
      /** Pro Server: Tunnel für Java (TCP) und/oder Bedrock (UDP), damit Freunde ohne Portfreigabe beitreten. */
      servers: z.record(z.string().max(40), z.object({ java: z.boolean().default(false), bedrock: z.boolean().default(false) })).default({}),
    })
    .default({}),
  /** Leistung: Verhalten im Akku-Betrieb (Laptop-Modus). `warn` meldet nur, `stop` stoppt die Server sicher. */
  performance: z.object({ laptopMode: z.enum(['off', 'warn', 'stop']).default('off') }).default({}),
  /** Oberfläche: Einfach zeigt nur die wichtigsten Optionen, Experte alles. */
  ui: z.object({ expert: z.boolean().default(false), compact: z.boolean().default(false), fontScale: z.number().min(0.85).max(1.3).default(1), animations: z.enum(['full', 'reduced', 'off']).default('full'),
    /** Seitenleiste: nach Platz, immer groß oder immer nur Symbole. */
    sidebar: z.enum(['auto', 'large', 'compact']).default('auto'),
    /** Startanimation. „Voll“ läuft nur beim ersten Start und nach einem Update ganz, sonst kurz. */
    splash: z.enum(['full', 'short', 'off']).default('full'),
    splashSound: z.boolean().default(false),
    /** Reihenfolge der Dashboard-Kacheln. Leer: Standard. */
    tiles: z.array(z.string().max(40)).max(20).default([]),
  }).default({}),
  /** Tray-Menü und Schnellansicht. */
  tray: z.object({ shortcut: z.string().max(40).default('CommandOrControl+Alt+M') }).default({}),
  /** Sicherheitscheck für Mods und Plugins. */
  security: z.object({ defender: z.boolean().default(false), autoQuarantine: z.boolean().default(true) }).default({}),
  /** Speicher: automatisch aufräumen (täglich, nur sichere Dinge, über den Papierkorb). Standardmäßig aus. */
  storage: z.object({ autoCleanup: z.boolean().default(false), maxAgeDays: z.number().int().min(3).max(365).default(14) }).default({}),
  /** Error-Assistent. */
  assistant: z
    .object({
      /** Automatisch beheben: fragen (Standard), immer (nur sichere Lösungen) oder nie. */
      autoFix: z.enum(['ask', 'always', 'never']).default('ask'),
      /** Unbekannte Fehler von einer KI erklären lassen (eigener Schlüssel, Log wird bereinigt). Standardmäßig aus. */
      ai: z.boolean().default(false),
    })
    .default({}),
  updates: z
    .object({
      channel: z.enum(['stable', 'beta']).default('stable'),
      autoInstall: z.boolean().default(true),
      checkIntervalHours: z.number().int().min(1).max(168).default(6),
      /** Wann ein fertig geladenes App-Update installiert wird: auf Knopfdruck, sobald niemand online ist, oder nachts. */
      installMode: z.enum(['manual', 'idle', 'night']).default('manual'),
      nightTime: z.string().regex(/^([01]\d|2[0-3]):[0-5]\d$/).default('04:00'),
      /** Mod-Updates: aus, nur fragen oder automatisch (mit Backup). */
      modUpdates: z.enum(['off', 'ask', 'auto']).default('ask'),
    })
    .default({}),
  notifications: z
    .object({
      desktop: z.boolean().default(true),
    })
    .default({}),
  /** Discord-Bot. Das Token liegt im Schlüsselbund, hier stehen nur Kennungen. */
  discord: z
    .object({
      enabled: z.boolean().default(false),
      /** Discord-Server, auf dem der Bot antwortet. Leer: auf dem ersten, in dem er ist. */
      guild: z.string().regex(/^\d{0,20}$/).default(''),
      /** Rollen, die `/status`, `/spieler` und `/adresse` nutzen dürfen. Leer: alle. */
      viewRoles: z.array(z.string().regex(/^\d{1,20}$/)).max(25).default([]),
      /** Rollen, die Server starten und stoppen dürfen. Leer: nur wer den Discord-Server verwaltet. */
      controlRoles: z.array(z.string().regex(/^\d{1,20}$/)).max(25).default([]),
      /** Kanal der Live-Status-Nachricht. Leer: keine. */
      statusChannel: z.string().regex(/^\d{0,20}$/).default(''),
      /** Chat-Brücke: Server → Kanal. */
      bridges: z.record(z.string().max(40), z.string().regex(/^\d{1,20}$/)).default({}),
    })
    .default({}),
  /** Benachrichtigungen aufs Handy. Das ntfy-Thema liegt im Schlüsselbund: Wer es kennt, liest mit. */
  phone: z
    .object({
      ntfy: z.boolean().default(false),
      server: z.string().max(200).regex(/^https?:\/\/[^\s/]+$/).default('https://ntfy.sh'),
      /** Als Direktnachricht vom Discord-Bot an diesen Nutzer. */
      discord: z.boolean().default(false),
      discordUser: z.string().regex(/^\d{0,20}$/).default(''),
      events: z.object({ crash: z.boolean().default(true), join: z.boolean().default(true), problem: z.boolean().default(true), update: z.boolean().default(true), backup: z.boolean().default(true) }).default({}),
      /** Ruhige Zeiten: Dann kommen nur Abstürze an. */
      quiet: z.object({ enabled: z.boolean().default(true), from: z.string().regex(/^([01]\d|2[0-3]):[0-5]\d$/).default('22:00'), to: z.string().regex(/^([01]\d|2[0-3]):[0-5]\d$/).default('08:00') }).default({}),
    })
    .default({}),
  /** Verschlüsselte Backups auf ein zweites Ziel. Passwort und Zugang liegen im Schlüsselbund. */
  offsite: z
    .object({
      kind: z.enum(['none', 'folder', 'webdav', 's3']).default('none'),
      /** Ordner auf USB-Stick, externer Festplatte oder im Netzwerk. */
      path: z.string().max(500).default(''),
      /** Adresse bei WebDAV und S3. */
      url: z.string().max(500).default(''),
      user: z.string().max(200).default(''),
      bucket: z.string().max(100).default(''),
      region: z.string().max(60).default('us-east-1'),
      schedule: z.enum(['manual', 'daily', 'weekly']).default('daily'),
      time: z.string().regex(/^([01]\d|2[0-3]):[0-5]\d$/).default('03:30'),
      /** So viele Stände je Server bleiben erhalten. */
      keep: z.number().int().min(1).max(200).default(14),
      /** Server, die nicht mitgesichert werden. */
      skip: z.array(z.string().max(40)).max(200).default([]),
    })
    .default({}),
  /** Modpack für Freunde: kleiner Download-Dienst auf diesem PC. */
  share: z.object({ enabled: z.boolean().default(false), port: z.number().int().min(1024).max(65535).default(47823) }).default({}),
  remote: z
    .object({
      enabled: z.boolean().default(false),
      /** `tunnel`: nur über Cloudflare Tunnel erreichbar (Loopback). `direct`: HTTPS mit eigenem Zertifikat auf allen Adressen. */
      mode: z.enum(['tunnel', 'direct']).default('tunnel'),
      /** Port der lokalen API. */
      port: z.number().int().min(1024).max(65535).default(47821),
      /** Nur diese Origins (z. B. https://trm.meinname.net) dürfen die API aus dem Browser aufrufen. */
      allowedOrigins: z.array(z.string().max(200).refine((o) => { try { const u = new URL(o); return u.origin === o && (u.protocol === 'https:' || u.hostname === 'localhost') } catch { return false } }, 'Ungültige Origin')).max(10).default([]),
      /** Öffentlicher Hostname der API (Tunnel-Adresse, z. B. craft.meinname.net). */
      publicHost: z.string().max(200).default(''),
      tlsCertPath: z.string().max(500).default(''),
      tlsKeyPath: z.string().max(500).default(''),
      /** Höchste Rolle, die über die API ausgeführt werden darf. */
      maxRole: z.enum(['viewer', 'moderator', 'admin']).default('admin'),
      uploadLimitMb: z.number().int().min(1).max(20480).default(1024),
      deviceName: z.string().max(60).default(''),
    })
    .default({}),
})

export type Settings = z.infer<typeof SettingsSchema>

export const defaultSettings: Settings = SettingsSchema.parse({})

/** Parses untrusted/old settings JSON; unknown or invalid values fall back to defaults. */
export function parseSettings(raw: unknown): Settings {
  const full = SettingsSchema.safeParse(raw)
  if (full.success) return full.data
  // Field-wise recovery so one bad value doesn't reset everything.
  const obj = typeof raw === 'object' && raw !== null ? (raw as Record<string, unknown>) : {}
  const out: Record<string, unknown> = {}
  for (const key of Object.keys(SettingsSchema.shape) as (keyof Settings)[]) {
    const field = SettingsSchema.shape[key]
    const r = field.safeParse(obj[key])
    out[key] = r.success ? r.data : field.parse(undefined)
  }
  return SettingsSchema.parse(out)
}

/** Deep-merges a partial patch into settings and validates the result. */
export function mergeSettings(current: Settings, patch: DeepPartial<Settings>): Settings {
  const merged = {
    ...current,
    ...patch,
    updates: { ...current.updates, ...(patch.updates ?? {}) },
    notifications: { ...current.notifications, ...(patch.notifications ?? {}) },
    remote: { ...current.remote, ...(patch.remote ?? {}) },
    sftp: { ...current.sftp, ...(patch.sftp ?? {}) },
    assistant: { ...current.assistant, ...(patch.assistant ?? {}) },
    storage: { ...current.storage, ...(patch.storage ?? {}) },
    security: { ...current.security, ...(patch.security ?? {}) },
    performance: { ...current.performance, ...(patch.performance ?? {}) },
    ui: { ...current.ui, ...(patch.ui ?? {}) },
    tray: { ...current.tray, ...(patch.tray ?? {}) },
    playit: { ...current.playit, ...(patch.playit ?? {}) },
    discord: { ...current.discord, ...(patch.discord ?? {}) },
    phone: { ...current.phone, ...(patch.phone ?? {}), events: { ...current.phone?.events, ...(patch.phone?.events ?? {}) }, quiet: { ...current.phone?.quiet, ...(patch.phone?.quiet ?? {}) } },
    offsite: { ...current.offsite, ...(patch.offsite ?? {}) },
    share: { ...current.share, ...(patch.share ?? {}) },
  }
  return parseSettings(merged)
}

export type DeepPartial<T> = { [K in keyof T]?: T[K] extends object ? DeepPartial<T[K]> : T[K] }
