// Nachgebautes Programm für die Oberflächentests: läuft in der Seite, bevor die App startet, und liefert feste Beispieldaten.
// Einstellbar über window.__trmTest: { servers, settings, info, slow, theme }.
(() => {
  const opt = window.__trmTest ?? {}
  const H = 3600e3, now = Date.now()
  const NAMES = ['Survival mit Freunden', 'Create Modpack', 'Bedrock Kreativ']
  const LOADER = [['paper', '1.21.4', 'java'], ['neoforge', '1.21.1', 'java'], ['bedrock', '1.21.50', 'bedrock']]
  const PLAYERS = ['Steve_TRM', 'xLena', 'Notch_99', 'Mia_K', 'Ben2010', 'Craft_Tom', 'Lisa_M', 'Jonas_7', 'Emma_W']
  const mk = (i) => {
    const [loader, mcVersion, edition] = LOADER[i % 3]
    const on = i % 3 !== 2
    return {
      id: `s${i}`, name: i < 3 ? NAMES[i] : `Testserver Nummer ${i + 1} mit einem recht langen Namen`, edition, loader, mcVersion, port: 25565 + i, ramMb: i === 1 ? 10240 : 6144,
      createdAt: new Date(now - (400 - i) * H).toISOString(), jvmPreset: 'aikar', autoRestart: true, autostart: false, smartStart: { enabled: false, idleMinutes: 10 }, launch: { type: 'jar', file: 'server.jar' },
      backup: { keep: 10 }, notify: { desktop: true, discord: false, joins: false }, limits: { priority: 'normal' }, crossplay: i === 0, bedrockPort: i === 0 ? 19132 : undefined,
      maxPlayers: on ? 20 : undefined, status: on ? 'running' : 'stopped', players: on ? PLAYERS.slice(0, i === 0 ? 9 : 5) : [], startedAt: on ? now - 3.2 * H : null, restarts: 0,
    }
  }
  const servers = Array.from({ length: opt.servers ?? 3 }, (_, i) => mk(i))
  const base = {
    language: 'de', theme: 'dark', accent: 'emerald', onboardingDone: true, runInBackground: true, calmMode: false, hardwareAcceleration: true,
    sftp: { enabled: false, port: 2022, access: 'local' }, playit: { enabled: false, servers: {} }, performance: { laptopMode: 'off' },
    ui: { expert: true, compact: false, fontScale: 1, animations: 'full', sidebar: 'auto', splash: 'off', splashSound: false, tiles: [] }, tray: { shortcut: 'CommandOrControl+Alt+M' },
    security: { defender: false, autoQuarantine: true }, storage: { autoCleanup: false, maxAgeDays: 14 }, assistant: { autoFix: 'ask', ai: false },
    updates: { channel: 'stable', autoInstall: true, checkIntervalHours: 6, installMode: 'manual', nightTime: '04:00', modUpdates: 'ask' }, notifications: { desktop: true },
    remote: { enabled: true, mode: 'tunnel', port: 47821, allowedOrigins: [], publicHost: '', tlsCertPath: '', tlsKeyPath: '', maxRole: 'admin', uploadLimitMb: 1024, deviceName: '' },
  }
  const merge = (a, b) => { const o = { ...a }; for (const k in b) o[k] = b[k] && typeof b[k] === 'object' && !Array.isArray(b[k]) ? merge(a[k] ?? {}, b[k]) : b[k]; return o }
  let settings = merge(base, opt.settings ?? {})
  const on = new Set()
  const emit = (name, payload) => { for (const [n, cb] of [...on]) if (n === name) cb(payload) }
  const LOG = ['[18:04:12 INFO]: Steve_TRM joined the game', '[18:04:30 INFO]: [Geyser] Bedrock-Spieler xLena verbunden', "[18:05:02 WARN]: Can't keep up! Is the server overloaded? Running 2041ms or 40 ticks behind", '[18:05:40 INFO]: Backup "auto-1805" fertig (412 MB)', '[18:06:11 INFO]: Notch_99 joined the game', '[18:06:58 INFO]: <Steve_TRM> wer kommt mit ins Nether?', '[18:07:03 ERROR]: Could not pass event PlayerMoveEvent to CustomJoin v1.0']
  const logs = Object.fromEntries(servers.map((s) => [s.id, s.status === 'running' ? Array.from({ length: opt.logLines ?? 60 }, (_, i) => LOG[i % LOG.length]) : []]))
  const stats = (i) => Array.from({ length: 60 }, (_, k) => ({ t: now - (60 - k) * 5000, cpu: (i ? 34 : 18) + 6 * Math.sin(k / 5), ramMb: (i ? 7900 : 4200) + 40 * Math.sin(k / 9), players: i ? 5 : 9, tps: i ? undefined : 19.9 }))
  const problem = { key: 'sodium', serverId: 's1', defId: 'client-mod', category: 'mods', title: 'Sodium läuft nur am Client', severity: 'warn', explain: 'Sodium läuft nur am Client. Deaktivieren und neu starten?', cause: 'Die Mod ist nur für das Spiel gedacht, nicht für Server.', steps: ['Mod deaktivieren', 'Server neu starten'], fix: { kind: 'disable-mod', label: 'Mod deaktivieren' }, params: {}, evidence: [{ line: 12, text: '[main/ERROR]: Mod sodium requires client' }], firstSeen: now - H, lastSeen: now - H / 2, count: 2, status: 'open' }
  const hits = [['GeyserMC', 'Bedrock-Spieler joinen auf deinen Java-Server', 4.1e6], ['LuckPerms', 'Rechte und Rollen für Spieler verwalten', 9.8e6], ['BlueMap', '3D-Weltkarte im Browser', 2.3e6], ['Chunky', 'Welt vorab generieren, weniger Lag beim Erkunden', 1.9e6], ['EssentialsX', 'Grundbefehle wie /home, /spawn und /tpa', 12e6], ['ViaVersion', 'Neuere Spielversionen auf älteren Servern', 7.4e6]].map(([title, description, downloads], i) => ({ source: 'modrinth', id: `m${i}`, slug: title.toLowerCase(), title, description, downloads, author: 'Team', categories: [] }))
  const installed = Array.from({ length: opt.mods ?? 6 }, (_, i) => i === 5 ? { file: 'CustomJoin.jar', enabled: true, size: 51200, source: 'manual' } : { file: `${(hits[i % 6].slug)}${i > 5 ? i : ''}.jar`, enabled: i !== 3, size: 2e6, source: 'modrinth', projectId: `m${i}`, title: hits[i % 6].title + (i > 5 ? ` ${i}` : ''), version: `2.${i}.0` })
  const verdicts = installed.map((m, i) => i === 5 ? { file: m.file, sha1: 'x', verdict: 'red', origin: { kind: 'unbekannt' }, findings: [{ id: 'a', title: 'Startet ein fremdes Programm', critical: true }], summary: 'Per SFTP hochgeladen, Herkunft unbekannt', scannedAt: now } : { file: m.file, sha1: `${i}`, verdict: i === 4 ? 'yellow' : 'green', origin: { kind: 'modrinth' }, findings: [], summary: 'Bekannt bei Modrinth', scannedAt: now })
  const remote = { enabled: true, listening: true, mode: 'tunnel', port: 47821, publicUrl: 'https://craft.example.net', tunnel: { phase: 'connected', host: 'craft.example.net', serviceInstalled: false, lines: [] }, devices: 1, sessions: [{ id: 'x1', user: 'max', role: 'admin', device: 'TRM-Seite', since: now - H }] }
  const usage = () => ({ cpu: 28, ramUsedMb: 11469, ramTotalMb: 32768, diskFreeGb: 182, uploadMbit: 4.8, battery: { percent: 86, plugged: true }, temperature: 52 })
  const cmd = {
    'app.info': () => ({ name: 'TRM-Craft', version: '2.0.0', platform: 'win32', dataDir: 'C:\\Users\\Max\\AppData\\Roaming\\TRM-Craft', isPackaged: true, userName: 'max', ...opt.info }),
    'settings.get': () => settings, 'settings.update': (p) => { settings = merge(settings, p); emit('settings.changed', settings); return settings }, 'settings.reset': () => settings,
    'updater.getState': () => ({ phase: opt.update ? 'available' : 'uptodate', currentVersion: '2.0.0', ...(opt.update ? { version: '2.1.0', notes: '### Neu\n- Neues Design\n- Startanimation\n\n### Fehlerbehebungen\n- Karte läuft nicht mehr im Hintergrund' } : {}) }),
    'updater.releases': () => [{ version: '2.0.0', date: new Date(now - 48 * H).toISOString(), notes: '### Neu\n- Jetzt in Rust gebaut\n- Läuft auf Windows und Linux', prerelease: false, current: true }, { version: '1.4.2', date: new Date(now - 400 * H).toISOString(), notes: '### Fehlerbehebungen\n- Java-Download', prerelease: false, current: false }],
    'servers.list': () => servers, 'servers.logs': (id) => logs[id] ?? [], 'stats.history': (id) => { const i = servers.findIndex((s) => s.id === id); return servers[i]?.status === 'running' ? stats(i % 3) : [] },
    'servers.start': (id) => set(id, { status: 'running', startedAt: Date.now() }), 'servers.stop': (id) => set(id, { status: 'stopped', startedAt: null, players: [] }), 'servers.restart': (id) => set(id, { status: 'running', startedAt: Date.now() }),
    'servers.command': ({ id, command }) => emit('servers.log', { id, line: `[18:08:00 INFO]: > ${command}` }),
    'servers.create': async ({ token, input }) => { for (let i = 1; i <= 3; i++) { emit('servers.progress', { token, label: 'Paper wird geladen', done: i, total: 3 }); await new Promise((r) => setTimeout(r, 40)) } const s = { ...mk(0), ...input, id: `neu${servers.length}`, status: 'stopped', players: [], startedAt: null }; servers.push(s); emit('servers.status', { ...s }); return s },
    'servers.delete': (id) => { servers.splice(servers.findIndex((s) => s.id === id), 1); emit('servers.removed', id) },
    'servers.update': ({ id, patch }) => set(id, patch), 'servers.properties.get': () => ({ motd: 'Willkommen', 'max-players': '20', difficulty: 'normal', gamemode: 'survival', pvp: 'true', 'view-distance': '10', 'online-mode': 'true', 'white-list': 'false' }),
    'servers.getIcon': () => null, 'servers.softwareStatus': () => ({ supported: true, current: '1.21.4-232', latest: '1.21.4-240', available: true }), 'system.memory': () => ({ totalMb: 32768, freeMb: 20000 }),
    'versions.list': () => ['1.21.4', '1.21.3', '1.20.6'].map((id) => ({ id, type: 'release' })), 'java.list': () => [{ major: 21, path: '/java/21' }, { major: 17, path: '/java/17' }],
    'mods.installed': () => installed, 'mods.search': (a) => ({ hits: hits.filter((h) => h.title.toLowerCase().includes(a.query.toLowerCase())), total: 6 }), 'mods.checkUpdates': () => [{ file: 'essentialsx.jar', title: 'EssentialsX', from: '2.4.0', to: '2.21.0' }],
    'mods.install': () => ({ installed: [{ title: 'BlueMap', file: 'bluemap.jar' }], warnings: [] }), 'mods.toggle': ({ file, enabled }) => { installed.find((m) => m.file === file).enabled = enabled },
    'security.list': () => verdicts, 'security.scan': () => verdicts, 'security.rules': () => ({ version: '2026.12', date: '2026-12-01', count: 42, source: 'eingebaut' }),
    'players.list': (id) => PLAYERS.map((name, i) => ({ name, online: !!servers.find((s) => s.id === id)?.players.includes(name), firstSeen: now - 900 * H, lastSeen: now - i * H, sessions: 12 + i, playMs: (40 - i * 3) * H })),
    'players.positions': (id) => (servers.find((s) => s.id === id)?.players ?? []).slice(0, 4).map((name, i) => ({ name, x: [12, 160, -140, 60][i], y: 70, z: [30, -90, -40, 150][i], dim: i === 3 ? 'the_nether' : 'overworld' })),
    'players.profile': ({ name }) => ({ entry: { name, online: true, firstSeen: now - 900 * H, lastSeen: now, sessions: 12, playMs: 40 * H }, avgMs: 3 * H, longestMs: 7 * H, share: 0.3, rank: 1, byHour: Array.from({ length: 24 }, (_, i) => i), byWeekday: [1, 2, 3, 4, 5, 6, 7], recent: [{ start: now - 5 * H, end: now - 3 * H }], flags: { op: true, banned: false, whitelisted: true } }),
    'files.list': ({ path }) => path ? [] : [{ name: 'plugins', dir: true, size: 0, modified: now }, { name: 'world', dir: true, size: 0, modified: now }, { name: 'server.properties', dir: false, size: 1200, modified: now }, { name: 'ops.json', dir: false, size: 90, modified: now }],
    'files.read': () => ({ content: 'motd=Willkommen\npvp=true\n', size: 26 }), 'worlds.list': () => [{ name: 'world', active: true, sizeBytes: 1.4e9, seed: '-42' }, { name: 'kreativ', active: false, sizeBytes: 2e8 }],
    'backups.list': () => [2, 26, 50].map((h, i) => ({ file: `backup-${i}.zip`, size: 4.1e8, created: now - h * H, label: i ? undefined : 'auto-1805' })), 'schedules.list': () => [{ id: 'z1', serverId: 's0', name: 'Nachts sichern', enabled: true, action: { type: 'backup' }, spec: { kind: 'daily', time: '04:00' } }],
    'net.info': () => ({ publicIp: '203.0.113.7', localIps: ['192.168.1.20'] }), 'net.join': (id) => id === 's0' ? { java: { address: 'xyz.playit.gg:12345' }, bedrock: { address: 'xyz.playit.gg', port: 19132 } } : { java: { address: '192.168.1.20:25566' } },
    'net.reach': () => [], 'net.upnp.status': () => ({ available: false, mapped: [] }), 'net.firewall.status': () => ({ supported: true, rules: [] }), 'net.domain.get': () => null, 'net.tunnel.state': () => ({ status: 'stopped', lines: [] }), 'net.cf.verify': () => ({ ok: false }),
    'sftp.status': () => ({ enabled: false, running: false, port: 2022, access: 'local', connections: [], users: [], addresses: [], tailscale: { installed: false, running: false, ips: [] } }), 'sftp.tailscale': () => ({ installed: false, running: false, ips: [] }), 'sftp.audit': () => [],
    'remote.status': () => remote, 'remote.devices': () => [{ id: 'd1', name: 'TRM-Seite', role: 'admin', canUpload: true, createdAt: now - 99 * H, lastSeen: now }], 'remote.uploads': () => [],
    'problems.counts': () => ({ s1: 1 }), 'problems.list': ({ serverId }) => serverId === 's1' ? [problem] : [], 'problems.preflight': () => [], 'problems.db.info': () => ({ version: '2026.12', date: '2026-12-01', count: 80, source: 'eingebaut' }), 'problems.fix': () => ({ ok: true, message: 'Behoben.' }),
    'health.all': () => Object.fromEntries(servers.map((s) => [s.id, s.status === 'running' ? { level: 'green', label: 'Gut', reasons: [] } : { level: 'grey', label: 'Aus', reasons: [] }])),
    'diagnose.run': () => [{ id: 'java', group: 'java', label: 'Java', status: 'ok', detail: 'Java 21 ist da' }, { id: 'ram', group: 'system', label: 'Arbeitsspeicher', status: 'warn', detail: 'Noch 3 GB frei' }, { id: 'net', group: 'netzwerk', label: 'Internet', status: 'ok', detail: 'Verbunden' }],
    'storage.scan': () => ({ breakdown: [{ key: 'worlds', label: 'Welten', bytes: 3.2e9 }, { key: 'backups', label: 'Backups', bytes: 1.2e9 }, { key: 'java', label: 'Java', bytes: 4e8 }], items: [{ id: 'l1', kind: 'old-log', label: 'latest.log.gz', detail: '30 Tage alt', bytes: 2e6 }], reclaimable: 2e6, freeGb: 182, totalGb: 931 }), 'storage.trash': () => [],
    'bench.history': () => [], 'secrets.has': () => false, 'app.crash.get': () => null, 'window.isMaximized': () => false, 'window.toggleMaximize': () => false,
    'setup.state': () => ({ os: 'windows', distro: null, choice: 'windows', dual: false, shared: null, dataDir: 'C:\\TRM', configDir: 'C:\\TRM', toolsDir: 'C:\\TRM', fastStartup: 'off', fastStartupAdvice: null, migration: null, autostart: 'off' }), 'setup.partitions': () => [], 'setup.sources': () => [],
    'window.usageDetails': () => null,
    'window.uiReady': () => { window.__uiReady = performance.now() }, 'window.usable': () => { window.__usable = performance.now() },
    'tray.state': () => ({ tooltip: 'TRM-Craft', state: 'ok', popup: null }),
  }
  function set(id, patch) { const s = servers.find((x) => x.id === id); if (!s) return; Object.assign(s, patch); emit('servers.status', { ...s }); return { ...s } }
  window.__calls = []
  window.trm = {
    async invoke(name, args) {
      window.__calls.push([name, args])
      if (opt.slow) await new Promise((r) => setTimeout(r, opt.slow))
      const wait = window.__delay?.(name, args)
      if (wait) await new Promise((r) => setTimeout(r, wait))
      if (opt.fail?.includes(name)) throw new Error('Absichtlicher Testfehler')
      const f = cmd[name]
      return structuredClone(f ? await f(args) : null) ?? null
    },
    on(name, cb) { const e = [name, cb]; on.add(e); return () => on.delete(e) },
  }
  window.__emit = emit
  if (!opt.quiet) setTimeout(() => { emit('system.usage', usage()); for (let i = 0; i < servers.length; i++) if (servers[i].status === 'running') emit('servers.stats', { id: servers[i].id, sample: stats(i % 3).at(-1) }) }, 300)
  setInterval(() => emit('system.usage', usage()), 2000)
})()
