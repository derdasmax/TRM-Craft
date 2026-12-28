// Gibt aus, nach wie vielen Sekunden der Inhalt der App zu sehen war. Aufruf: node inhalt-windows.mjs <programm> <debug-port>
import { execFileSync, spawn } from 'node:child_process'
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const t0 = Date.now()
const p = spawn(process.argv[2], [], { stdio: 'ignore' })
try {
  let page
  for (let i = 0; i < 200 && !page; i++) {
    await sleep(100)
    page = await fetch(`http://127.0.0.1:${process.argv[3]}/json`).then((r) => r.json()).then((l) => l.find((x) => x.type === 'page' && !x.url.includes('view='))).catch(() => undefined)
  }
  if (!page) throw new Error('Kein Zugang zur Oberfläche')
  await sleep(2500)
  const ws = new WebSocket(page.webSocketDebuggerUrl)
  await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no })
  const code = `new Promise((r) => { const all = []; const o = new PerformanceObserver((l) => all.push(...l.getEntries())); o.observe({ type: 'largest-contentful-paint', buffered: true }); setTimeout(() => r(JSON.stringify(all.map((e) => ({ at: performance.timeOrigin + e.startTime, size: e.size, tag: e.element?.tagName, text: (e.element?.textContent ?? '').slice(0, 30) })))), 200) })`
  const got = new Promise((r) => { ws.onmessage = (m) => r(JSON.parse(m.data).result?.result?.value) })
  ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression: code, awaitPromise: true } }))
  const list = JSON.parse(await got); const last = list.at(-1)
  if (!last) throw new Error('Nichts gezeichnet')
  console.error(list.map((e) => `${Math.round(e.at - t0)} ms ${e.tag} ${e.size} „${e.text}“`).join(' | '))
  console.log(((last.at - t0) / 1000).toFixed(3))
} finally {
  try { execFileSync('taskkill', ['/PID', String(p.pid), '/T', '/F'], { stdio: 'ignore' }) } catch { /* schon weg */ }
  await sleep(1500)
}
process.exit(0)
