// Sucht Speicherlecks: wechselt sehr oft durch alle Seiten und Reiter und vergleicht den Speicher. node e2e/ui/speicher.mjs [runden]
import { chromium, open, serve } from './hilfe.mjs'
const rounds = Number(process.argv[2]) || 12
const web = await serve()
const b = await chromium.launch({ args: ['--js-flags=--expose-gc'] })
const p = await open(b, web.url, { width: 1280, height: 800 })
const cdp = await p.context().newCDPSession(p)
await cdp.send('Performance.enable')
const go = async (page, id) => { await p.evaluate(([page, id]) => window.__emit('app.navigate', { page, id }), [page, id]); await p.waitForTimeout(40) }
const lap = async () => {
  for (const x of ['dashboard', 'problems', 'network', 'updates', 'mods', 'diagnose', 'storage', 'security', 'settings']) await go(x)
  await go('server', 's0')
  const tabs = p.locator('main [role=radiogroup]').first().locator('[role=radio]')
  for (let i = 0, n = await tabs.count(); i < n; i++) { await tabs.nth(i).click(); await p.waitForTimeout(30) }
  await p.keyboard.press('Control+k'); await p.waitForTimeout(40); await p.keyboard.press('Escape')
}
const once = async () => {
  // Die Attrappe merkt sich jeden Aufruf, das zählt nicht zur App.
  await p.evaluate(() => { window.__calls.length = 0; for (let i = 0; i < 3; i++) window.gc() })
  const m = Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map((x) => [x.name, x.value]))
  return { heap: m.JSHeapUsedSize / 1048576, nodes: m.Nodes, listeners: m.JSEventListeners }
}
// Immer auf derselben ruhigen Seite messen. Die zuletzt verlassene Seite gibt der Browser erst nach und nach frei,
// deshalb zählt der kleinste von mehreren Werten: Ein echtes Leck bleibt in allen.
const size = async () => {
  await go('dashboard')
  const all = []
  for (let i = 0; i < 6; i++) { await p.waitForTimeout(400); all.push(await once()) }
  const min = (k) => Math.min(...all.map((x) => x[k]))
  return { heap: min('heap'), nodes: min('nodes'), listeners: min('listeners') }
}
// Die ersten Runden laden Seiten und füllen Zwischenspeicher, das ist kein Leck.
for (let i = 0; i < 4; i++) await lap()
const a = await size()
for (let i = 0; i < rounds; i++) await lap()
const z = await size()
const show = (m) => `${m.heap.toFixed(1)} MB, ${m.nodes} Knoten, ${m.listeners} Listener`
console.log(`Nach 4 Runden: ${show(a)}\nNach ${rounds + 4} Runden: ${show(z)}`)
const bad = z.heap > a.heap * 1.15 + 1 || z.listeners > a.listeners * 1.1 + 20 || z.nodes > a.nodes * 1.1 + 100
console.log(bad ? 'FEHLER Speicher wächst beim Seitenwechsel' : 'OK Speicher bleibt gleich')
await b.close(); web.close(); process.exit(bad ? 1 : 0)
