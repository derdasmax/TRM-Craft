// Misst Start, Speicher und CPU-Last der fertigen App. Beliebig oft wiederholbar, auf Windows und Linux gleich.
// Aufruf:  node scripts/messen.mjs <programm> [--name vorher] [--laeufe 5] [--ruhe 20] [--grenzen] [--json datei]
//   Linux ohne Bildschirm:  dbus-run-session -- xvfb-run -a -s "-screen 0 1400x900x24" node scripts/messen.mjs …
//   --grenzen    Fehlercode 1, wenn ein Wert über den Grenzen aus docs/PERFORMANCE.md liegt (für die CI)
import { spawn, execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

const argv = process.argv.slice(2)
const opt = (n, d) => { const i = argv.indexOf(`--${n}`); return i < 0 ? d : argv[i + 1] }
const exe = resolve(argv[0] ?? ''); const WIN = process.platform === 'win32'
if (!argv[0] || !existsSync(exe)) { console.error('Aufruf: node scripts/messen.mjs <programm>'); process.exit(2) }
const runs = Number(opt('laeufe', 5)), calm = Number(opt('ruhe', 20)), name = opt('name', 'App')
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const median = (l) => { const s = [...l].sort((a, b) => a - b); return s[Math.floor(s.length / 2)] ?? NaN }

/** Grenzen für die CI: großzügig, weil geteilte Rechner schwanken. Sie fangen echte Rückschritte ab. */
const LIMITS = WIN ? { bedienbar: 2500, ram: 125, cpu: 3 } : { bedienbar: 2500, ram: 290, cpu: 4 }

const root = mkdtempSync(join(tmpdir(), 'trm-messen-'))
const env = { ...process.env, TRM_DATA_DIR: join(root, 'daten'), XDG_CONFIG_HOME: join(root, 'cfg'), ...(WIN ? { APPDATA: join(root, 'cfg'), LOCALAPPDATA: join(root, 'local') } : {}) }
mkdirSync(env.TRM_DATA_DIR, { recursive: true }); mkdirSync(join(root, 'cfg'), { recursive: true })
writeFileSync(join(env.TRM_DATA_DIR, 'settings.json'), JSON.stringify({ onboardingDone: true, runInBackground: false, ...(opt('einstellungen') ? JSON.parse(opt('einstellungen')) : {}) }))

/** Prozess samt allen Kindern, mit CPU-Sekunden und privatem Speicher (MB). */
function usage(pid) {
  if (WIN) {
    const ps = `$a=Get-CimInstance Win32_Process|Select ProcessId,ParentProcessId;$o=@(${pid});for($i=0;$i -lt $o.Count;$i++){$o+=@($a|?{$_.ParentProcessId -eq $o[$i] -and $o -notcontains $_.ProcessId}|%{[int]$_.ProcessId})};$c=(Get-Process -Id $o -EA SilentlyContinue|Measure-Object CPU -Sum).Sum;$m=(Get-CimInstance Win32_PerfRawData_PerfProc_Process|?{$o -contains [int]$_.IDProcess}|Measure-Object WorkingSetPrivate -Sum).Sum/1MB;ConvertTo-Json @{cpu=$c;ram=$m;n=$o.Count}`
    return JSON.parse(execFileSync('powershell', ['-NoProfile', '-Command', ps], { encoding: 'utf8' }))
  }
  const stat = new Map()
  for (const p of readdirSync('/proc').filter((x) => /^\d+$/.test(x))) {
    try { const f = readFileSync(`/proc/${p}/stat`, 'utf8'); const r = f.slice(f.lastIndexOf(')') + 2).split(' '); stat.set(+p, { parent: +r[1], cpu: (+r[11] + +r[12]) / 100 }) } catch { /* gerade beendet */ }
  }
  const ids = [pid]; for (let i = 0; i < ids.length; i++) for (const [p, s] of stat) if (s.parent === ids[i] && !ids.includes(p)) ids.push(p)
  let cpu = 0, ram = 0
  for (const p of ids) { cpu += stat.get(p)?.cpu ?? 0; try { ram += Number(/^Pss:\s+(\d+)/m.exec(readFileSync(`/proc/${p}/smaps_rollup`, 'utf8'))?.[1] ?? 0) / 1024 } catch { /* gerade beendet */ } }
  return { cpu, ram, n: ids.length }
}
function kill(pid) {
  if (WIN) { try { execFileSync('taskkill', ['/PID', String(pid), '/T', '/F'], { stdio: 'ignore' }) } catch { /* schon weg */ } } else { try { process.kill(pid, 'SIGKILL') } catch { /* schon weg */ } }
}
async function start(i) {
  const marks = join(root, `marken-${i}`)
  const t0 = Date.now()
  const p = spawn(exe, [], { env: { ...env, TRM_BENCH_FILE: marks }, stdio: 'ignore' })
  const out = {}
  for (let k = 0; k < 3000 && !out.bedienbar; k++) { await sleep(10); if (existsSync(marks)) for (const l of readFileSync(marks, 'utf8').split('\n')) { const [n, ms] = l.split(' '); if (n) out[n] ??= ms - t0 } }
  return { p, out }
}
const load = async (pid, sec) => { const a = usage(pid), t = Date.now(); await sleep(sec * 1000); const b = usage(pid); return { cpu: ((b.cpu - a.cpu) / ((Date.now() - t) / 1000)) * 100, ram: b.ram, n: b.n } }

const res = { name, system: process.platform, kalt: null, fenster: [], bedienbar: [] }
try {
  for (let i = 0; i <= runs; i++) {
    const { p, out } = await start(i)
    if (!out.bedienbar) throw new Error('Die App wurde nicht bedienbar.')
    if (i === 0) res.kalt = out; else { res.fenster.push(out.fenster); res.bedienbar.push(out.bedienbar) }
    if (i === runs) {
      await sleep(8000)
      Object.assign(res, await load(p.pid, calm))
      res.leerlaufSek = calm
    }
    kill(p.pid); await sleep(700)
  }
  res.ram = Math.round(res.ram * 10) / 10; res.cpu = Math.round(res.cpu * 100) / 100
  res.groesseMb = Math.round((statSync(exe).size / 1048576) * 10) / 10
  const line = `${name}: erster Start ${res.kalt.fenster}/${res.kalt.bedienbar} ms | Start ${median(res.fenster)} ms bis zum Bild, ${median(res.bedienbar)} ms bedienbar (${res.bedienbar.join(', ')}) | RAM ${res.ram} MB in ${res.n} Prozessen | CPU ${res.cpu} % eines Kerns | Programm ${res.groesseMb} MB`
  console.log(line)
  if (process.env.GITHUB_STEP_SUMMARY) writeFileSync(process.env.GITHUB_STEP_SUMMARY, `- ${line}\n`, { flag: 'a' })
  if (opt('json')) writeFileSync(opt('json'), JSON.stringify(res, null, 2))
  if (argv.includes('--grenzen')) {
    const got = { bedienbar: median(res.bedienbar), ram: res.ram, cpu: res.cpu }
    for (const [k, max] of Object.entries(LIMITS)) { const ok = got[k] <= max; console.log(`${ok ? 'OK  ' : 'FEHLER'} ${k}: ${got[k]} (Grenze ${max})`); if (!ok) process.exitCode = 1 }
  }
} finally {
  await sleep(300); rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 })
}
void page
