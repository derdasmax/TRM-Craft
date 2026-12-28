import { useEffect } from 'react'
import { invoke } from './bridge'

export interface Visibility { ok: boolean; why: string; opacity: number }

/** Prüft, ob der Seitenbereich wirklich zu sehen ist: im Bild, mit Höhe, deckend und mit Text. */
export function checkPageVisible(): Visibility {
  const main = document.querySelector('main')
  const pg = main?.querySelector<HTMLElement>('[data-page]')
  if (!main || !pg) return { ok: false, why: 'kein Seitenbereich im DOM', opacity: 0 }
  let opacity = 1
  for (let el: HTMLElement | null = pg; el && el !== document.documentElement; el = el.parentElement) {
    const cs = getComputedStyle(el)
    opacity *= Number(cs.opacity)
    if (cs.display === 'none' || cs.visibility === 'hidden') return { ok: false, why: `${el.tagName.toLowerCase()} ist ${cs.display === 'none' ? 'display:none' : 'visibility:hidden'}`, opacity }
  }
  if (opacity < 0.99) return { ok: false, why: `Deckkraft ${opacity.toFixed(2)}`, opacity }
  const r = pg.getBoundingClientRect()
  if (r.height < 40) return { ok: false, why: `Höhe ${Math.round(r.height)} px`, opacity }
  if ((pg.innerText || '').replace(/\s+/g, ' ').trim().length < 8) return { ok: false, why: 'kein sichtbarer Text', opacity }
  return { ok: true, why: '', opacity }
}

const log = (level: 'warn' | 'error', msg: string) => { console[level === 'warn' ? 'warn' : 'error'](msg); void invoke('app.log', { level, msg }).catch(() => {}) }

/**
 * Wächter gegen leere Seiten. Nach jedem Seitenwechsel:
 *  - nach 250 ms: Ist der Inhalt noch unsichtbar (hängende Animation), wird er sofort sichtbar gemacht.
 *  - nach 1,2 s: Ist die Seite leer, wird sie einmal neu aufgebaut. Bleibt sie leer, zeigt die App einen Fehlerzustand.
 * Jeder Vorfall steht im renderer.log.
 */
export function useBlankGuard(watch: string, enabled: boolean, onBlank: (stage: 'retry' | 'failed', why: string) => void) {
  useEffect(() => {
    if (!enabled) return
    const force = (v: Visibility) => {
      document.querySelector<HTMLElement>('main [data-page]')?.setAttribute('data-force-visible', '')
      log('warn', `Seite „${watch}“ war noch unsichtbar (${v.why}): sichtbar erzwungen`)
    }
    let t1b: ReturnType<typeof setTimeout> | undefined, t1: ReturnType<typeof setTimeout> | undefined, t2: ReturnType<typeof setTimeout> | undefined
    const first = () => {
      const v = checkPageVisible()
      if (v.ok || v.opacity >= 0.99) return
      // Läuft die Einblendung noch (z. B. weil der Start den Rechner kurz auslastet), bekommt sie genau noch ihre eigene Dauer. Sonst sofort erzwingen.
      const running = document.querySelector<HTMLElement>('main [data-page]')?.getAnimations().some((a) => a.playState === 'running')
      if (!running) return force(v)
      t1b = setTimeout(() => { const w = checkPageVisible(); if (!w.ok && w.opacity < 0.99) force(w) }, 220)
    }
    const second = () => {
      const v = checkPageVisible()
      if (v.ok) return
      log('error', `Seite „${watch}“ ist leer (${v.why}). Wird neu aufgebaut. DOM: ${document.querySelector('main')?.innerHTML.slice(0, 300) ?? '(kein main)'}`)
      onBlank('retry', v.why)
      setTimeout(() => {
        const w = checkPageVisible()
        if (!w.ok) { log('error', `Seite „${watch}“ blieb nach dem Neuaufbau leer (${w.why})`); onBlank('failed', w.why) }
      }, 1200)
    }
    const watchNow = () => { t1 = setTimeout(first, 250); t2 = setTimeout(second, 1200) }
    // Solange das Startbild davor liegt, blendet es die Seite selbst ein. Erst danach zählt, was zu sehen ist.
    const waits = !!document.getElementById('splash')
    if (waits) window.addEventListener('trm:splash-done', watchNow, { once: true }); else watchNow()
    return () => { window.removeEventListener('trm:splash-done', watchNow); clearTimeout(t1); clearTimeout(t2); clearTimeout(t1b) }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [watch, enabled])
}
