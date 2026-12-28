// Kleiner Update-Server für die Prüfungen der CI. Er bietet die Pakete aus einem Ordner so an wie GitHub.
// Aufruf: node e2e/update-server.mjs <port> <version> <ordner-mit-paketen-und-signaturen>
import { createReadStream, readFileSync, readdirSync, statSync } from 'node:fs'
import { createServer } from 'node:http'
import { basename, join } from 'node:path'

const [port, version, dir] = process.argv.slice(2)
const files = readdirSync(dir, { recursive: true }).map((f) => join(dir, String(f))).filter((f) => f.endsWith('.sig')).map((f) => f.slice(0, -4))
const kinds = { 'linux-x86_64-user': '.tar.gz', 'linux-x86_64-appimage': '.AppImage', 'windows-x86_64': '-setup.exe', 'windows-x86_64-nsis': '-setup.exe' }
const platforms = {}
for (const [t, end] of Object.entries(kinds)) {
  const f = files.find((x) => x.endsWith(end))
  if (f) platforms[t] = { url: `http://127.0.0.1:${port}/${encodeURIComponent(basename(f))}`, signature: readFileSync(`${f}.sig`, 'utf8').trim() }
}
createServer((q, r) => {
  const name = decodeURIComponent(q.url.slice(1))
  console.log(new Date().toISOString(), q.url)
  if (name === 'latest.json') return r.end(JSON.stringify({ version, notes: '### Neu\n- Probe', pub_date: new Date().toISOString(), platforms }))
  const f = files.find((x) => basename(x) === name)
  if (!f) { r.statusCode = 404; return r.end() }
  r.setHeader('content-length', statSync(f).size)
  createReadStream(f).pipe(r)
}).listen(Number(port), '127.0.0.1', () => console.log(`bereit: ${version} für ${Object.keys(platforms).join(', ')}`))
