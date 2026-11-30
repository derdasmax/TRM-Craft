import { invoke } from './bridge'
import { useStore } from './store'

const desc = (n: EventTarget | Node | null | undefined): string => {
  if (!(n instanceof Element)) return String(n?.constructor?.name ?? n)
  const cls = (n.getAttribute('class') ?? '').split(/\s+/).filter(Boolean).slice(0, 4).join('.')
  return `${n.tagName.toLowerCase()}${n.id ? `#${n.id}` : ''}${cls ? `.${cls}` : ''}`.slice(0, 90)
}
const top = (m: Map<string, number>, n = 8) => [...m].sort((a, b) => b[1] - a[1]).slice(0, n).map(([k, v]) => `${v}× ${k}`)
const inc = (m: Map<string, number>, k: string) => m.set(k, (m.get(k) ?? 0) + 1)

/** Laufende CSS-/Web-Animationen mit Ziel-Element, vor allem Endlos-Animationen. */
function animations() {
  const out = new Map<string, number>()
  for (const a of document.getAnimations()) {
    const eff = a.effect as KeyframeEffect | null
    const timing = eff?.getComputedTiming()
    const name = (a as CSSAnimation).animationName ?? ((a as CSSTransition).transitionProperty ? `transition:${(a as CSSTransition).transitionProperty}` : 'web-animation')
    inc(out, `${name}${timing?.iterations === Infinity ? ' (endlos)' : ''} → ${desc(eff?.target)}`)
  }
  return top(out, 12)
}

/**
 * Zeichnet `ms` Millisekunden lang auf, was die Oberfläche tut, und liefert einen Text-Bericht.
 * Er zeigt: laufende Animationen, neu aufgebaute Elemente, Fokuswechsel, Store-Änderungen, lange Aufgaben,
 * Layout-Verschiebungen sowie Ereignisse und Grafik-Status aus dem Hauptprozess.
 */
export async function captureFlickerReport(ms = 10_000): Promise<string> {
  const before = ((await invoke('debug.report').catch(() => null)) ?? {}) as Record<string, unknown>
  const mutAdded = new Map<string, number>(), mutRemoved = new Map<string, number>(), attrs = new Map<string, number>()
  const mo = new MutationObserver((list) => {
    for (const r of list) {
      if (r.type === 'childList') { r.addedNodes.forEach((n) => n.nodeType === 1 && inc(mutAdded, desc(n))); r.removedNodes.forEach((n) => n.nodeType === 1 && inc(mutRemoved, desc(n))) }
      else inc(attrs, `${desc(r.target)} [${r.attributeName}]`)
    }
  })
  mo.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ['class', 'style'] })
  const focusEv = new Map<string, number>()
  const onFocus = (e: FocusEvent) => inc(focusEv, `Fokus auf ${desc(e.target)}`)
  document.addEventListener('focusin', onFocus)
  const storeChanges = new Map<string, number>()
  const unsub = useStore.subscribe((s, prev) => { for (const k of Object.keys(s) as (keyof typeof s)[]) if (s[k] !== prev[k] && typeof s[k] !== 'function') inc(storeChanges, String(k)) })
  const longTasks: number[] = []
  let shift = 0
  const po = new PerformanceObserver((l) => { for (const e of l.getEntries()) { if (e.entryType === 'longtask') longTasks.push(Math.round(e.duration)); else if (e.entryType === 'layout-shift') shift += (e as unknown as { value: number }).value } })
  try { po.observe({ entryTypes: ['longtask', 'layout-shift'] }) } catch { /* nicht überall verfügbar */ }
  const animStart = animations()
  await new Promise((r) => setTimeout(r, ms / 2))
  const animMid = animations()
  await new Promise((r) => setTimeout(r, ms / 2))
  mo.disconnect(); po.disconnect(); unsub(); document.removeEventListener('focusin', onFocus)
  const after = ((await invoke('debug.report').catch(() => null)) ?? {}) as Record<string, unknown>
  const evB = (before.events ?? {}) as Record<string, number>, evA = (after.events ?? {}) as Record<string, number>
  const events = Object.fromEntries(Object.keys(evA).map((k) => [k, +(((evA[k] ?? 0) - (evB[k] ?? 0)) / (ms / 1000)).toFixed(2)]).filter(([, v]) => (v as number) > 0))
  const s = useStore.getState()
  const report = {
    dauerSekunden: ms / 1000,
    app: { version: after.version, electron: after.electron, chrome: after.chrome, system: after.platform, grafikbeschleunigung: after.hardwareAcceleration, gpu: after.gpu },
    ansicht: { seite: s.page, reiter: s.serverTab, ruhigeDarstellung: s.settings.calmMode, animationenReduzieren: window.matchMedia('(prefers-reduced-motion: reduce)').matches, fenster: `${innerWidth}x${innerHeight} @${devicePixelRatio}` },
    server: after.servers,
    prozesse: after.processes,
    ereignisseProSekunde: events,
    storeAenderungenInZeitraum: top(storeChanges, 12),
    laufendeAnimationenAmAnfang: animStart,
    laufendeAnimationenInDerMitte: animMid,
    neuErzeugteElemente: top(mutAdded),
    entfernteElemente: top(mutRemoved),
    stilUndKlassenwechsel: top(attrs, 10),
    fokuswechsel: top(focusEv),
    langeAufgabenMs: longTasks,
    layoutVerschiebungen: +shift.toFixed(4),
  }
  return JSON.stringify(report, null, 2)
}
