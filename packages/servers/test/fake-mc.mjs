// Ersatz für einen Minecraft-Server (nur Tests): RCON, Server List Ping, `list` über stdin und Logzeilen in verschiedenen Formaten.
// Die Spieler stehen in „players.txt“ (Komma-getrennt) und können vom Test geändert werden, ohne dass eine Logzeile erscheint.
import { createServer } from 'node:net'
import { existsSync, readFileSync } from 'node:fs'
import { createInterface } from 'node:readline'

const props = existsSync('server.properties') ? Object.fromEntries(readFileSync('server.properties', 'utf8').split('\n').filter((l) => l.includes('=') && !l.startsWith('#')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)])) : {}
const players = () => (existsSync('players.txt') ? readFileSync('players.txt', 'utf8').split(',').map((s) => s.trim()).filter(Boolean) : [])
const bedrock = process.env.FAKE_BEDROCK === '1'
const style = process.env.FAKE_STYLE ?? 'vanilla'
const stamp = { vanilla: '[12:00:01] [Server thread/INFO]: ', fabric: '[12:00:01] [Server thread/INFO] (Minecraft) ', paper: '[12:00:01 INFO]: ', bedrock: '[2025-01-01 12:00:01:000 INFO] ' }[style]
console.log(`${stamp}Starting server`)

// RCON
const body = (id, type, text) => { const b = Buffer.from(text); const o = Buffer.alloc(14 + b.length); o.writeInt32LE(10 + b.length, 0); o.writeInt32LE(id, 4); o.writeInt32LE(type, 8); b.copy(o, 12); return o }
if (props['enable-rcon'] === 'true') {
  createServer((s) => {
    let buf = Buffer.alloc(0)
    s.on('error', () => {})
    s.on('data', (d) => {
      buf = Buffer.concat([buf, d])
      while (buf.length >= 4 && buf.length >= 4 + buf.readInt32LE(0)) {
        const len = buf.readInt32LE(0); const id = buf.readInt32LE(4); const type = buf.readInt32LE(8); const text = buf.subarray(12, 4 + len - 2).toString(); buf = buf.subarray(4 + len)
        if (type === 3) { s.write(body(text === props['rcon.password'] ? id : -1, 2, '')) }
        else if (type === 2) { const p = players(); s.write(body(id, 0, text === 'list' ? `There are ${p.length} of a max of 20 players online: ${p.join(', ')}` : /^data get entity \w+ Pos$/.test(text) ? `${text.split(' ')[3]} has the following entity data: [${(text.length * 7) % 90 - 40}.5d, 64.0d, ${(text.length * 13) % 80 - 30}.5d]` : /^data get entity \w+ Dimension$/.test(text) ? `${text.split(' ')[3]} has the following entity data: "minecraft:overworld"` : 'Unknown command')); s.end() }
      }
    })
  }).listen(Number(props['rcon.port']), '127.0.0.1')
}
// Server List Ping
const vi = (n) => { const o = []; do { let b = n & 127; n >>>= 7; if (n) b |= 128; o.push(b) } while (n); return Buffer.from(o) }
if (props['server-port'] && !bedrock) {
  createServer((s) => {
    s.on('error', () => {})
    s.once('data', () => setTimeout(() => {
      const json = Buffer.from(JSON.stringify({ version: { name: 'Fake', protocol: 765 }, players: { online: players().length, max: 20, sample: players().map((name) => ({ name, id: '0' })) } }))
      const payload = Buffer.concat([vi(0), vi(json.length), json])
      s.write(Buffer.concat([vi(payload.length), payload]))
    }, 20))
  }).listen(Number(props['server-port']), '127.0.0.1')
}
// Testhilfe: Mit „FAKE_CRASH_IF=pfad“ stürzt der Server beim Start ab, solange diese Datei existiert (z. B. eine „schlechte“ Mod).
if (process.env.FAKE_CRASH_IF && existsSync(process.env.FAKE_CRASH_IF)) {
  console.log(`${stamp}---- Minecraft Crash Report ----`)
  console.log(`${stamp}Description: Exception in server tick loop`)
  setTimeout(() => process.exit(1), 400)
} else setTimeout(() => console.log(`${stamp}Done (1.2s)! For help, type "help"`), 100)
createInterface({ input: process.stdin }).on('line', (l) => {
  const [cmd, ...rest] = l.trim().split(' ')
  if (cmd === 'stop') process.exit(0)
  if (cmd === 'raw') console.log(rest.join(' '))
  if (cmd === 'crash') process.exit(Number(rest[0] ?? 1))
  if (cmd === 'join') console.log(`${stamp}${rest.join(' ')} joined the game`)
  if (cmd === 'leave') console.log(`${stamp}${rest.join(' ')} left the game`)
  if (cmd === 'list' && bedrock) { const p = players(); console.log(`${stamp}There are ${p.length}/30 players online:`); console.log(p.join(', ')) }
})
