import { springKeys } from './lib/spring'
import type { SplashMode } from './boot'

/** Alle Zeiten in Millisekunden ab dem ersten Bild. Die volle Fassung dauert bis zum Ende des Flugs rund 2,1 s, die kurze rund 0,5 s: Ihr Logo fliegt los, sobald die App steht. */
export const TIMES = {
  full: { roof: 260, stem: 470, bow: 690, leg: 900, sheen: 1120, text: 1080, drawn: 1180, hold: 1620 },
  short: { roof: 0, stem: 0, bow: 0, leg: 0, sheen: 0, text: 0, drawn: 0, hold: 120 },
  fade: { roof: 0, stem: 0, bow: 0, leg: 0, sheen: 0, text: 0, drawn: 0, hold: 120 },
  fly: 440,
  /** Ab hier zeigt das Startbild, worauf es wartet. */
  waiting: 700,
}
export interface Splash { drawn: Promise<void>; ready(): void; progress(v: number): void; fail(text: string): void }

/** Nach dem ersten fertigen Bild. Der Zeitgeber fängt ab, dass ein verstecktes Fenster keine Bilder zeichnet. */
export function firstFrame(fn: () => void, limit = 120): void {
  let done = false
  const go = () => { if (!done) { done = true; fn() } }
  requestAnimationFrame(() => requestAnimationFrame(go))
  setTimeout(go, limit)
}

const SVG = 'http://www.w3.org/2000/svg'
const DEFS = '<defs><linearGradient id="sp-tile" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#343C44"/><stop offset=".55" stop-color="#1A1F24"/><stop offset="1" stop-color="#0F1215"/></linearGradient><linearGradient id="sp-shine" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".16"/><stop offset=".45" stop-color="#fff" stop-opacity="0"/></linearGradient><linearGradient id="sp-edge" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".22"/><stop offset=".3" stop-color="#fff" stop-opacity=".05"/><stop offset="1" stop-color="#fff" stop-opacity=".02"/></linearGradient><linearGradient id="sp-r" gradientUnits="userSpaceOnUse" x1="0" y1="70" x2="0" y2="160"><stop offset="0" stop-color="#86F2B6"/><stop offset="1" stop-color="#22B866"/></linearGradient><linearGradient id="sp-t" gradientUnits="userSpaceOnUse" x1="0" y1="40" x2="0" y2="160"><stop offset="0" stop-color="#fff"/><stop offset="1" stop-color="#C9D2DA"/></linearGradient></defs>'
const TILE = `<svg viewBox="0 0 200 200" width="100%" height="100%">${DEFS}<rect width="200" height="200" rx="46" fill="url(#sp-tile)"/><rect width="200" height="200" rx="46" fill="url(#sp-shine)"/><rect x="1" y="1" width="198" height="198" rx="45" fill="none" stroke="url(#sp-edge)" stroke-width="2"/></svg>`

const div = (cls: string, parent: Element, html = ''): HTMLDivElement => { const d = document.createElement('div'); d.className = cls; d.innerHTML = html; parent.appendChild(d); return d }
/** Kästchen im Koordinatensystem des Zeichens (wie im Logo: `translate(100 100) scale(.78) translate(-96 -104)`), in Prozent der Kachel. */
const pct = (x: number, y: number) => [((x - 96) * 0.78 + 100) / 2, ((y - 104) * 0.78 + 100) / 2] as const

/**
 * Ein Teil des Zeichens in einem festen Ausschnitt. Er fährt aus dem Teil heraus, an dem er hängt: der Stamm aus dem Dach,
 * der Bogen aus dem Stamm, das Bein aus dem Bogen. So bleiben die runden Enden rund, und es bewegt sich nur `transform`.
 */
function part(logo: Element, box: [number, number, number, number], path: string, stroke: string): SVGSVGElement {
  const [l, t] = pct(box[0], box[1]), [r, b] = pct(box[2], box[3])
  const clip = div('sp-clip', logo)
  Object.assign(clip.style, { left: `${l}%`, top: `${t}%`, width: `${r - l}%`, height: `${b - t}%` })
  const s = document.createElementNS(SVG, 'svg')
  s.setAttribute('viewBox', '0 0 200 200')
  const k = 100 / (r - l), m = 100 / (b - t)
  Object.assign(s.style, { width: `${100 * k}%`, height: `${100 * m}%`, left: `${-l * k}%`, top: `${-t * m}%` })
  s.innerHTML = `<g transform="translate(100 100) scale(.78) translate(-96 -104)" fill="none" stroke="url(#${stroke})" stroke-width="20" stroke-linecap="round" stroke-linejoin="round"><path d="${path}"/></g>`
  clip.appendChild(s)
  return s
}

/** Verschiebung in Einheiten des Zeichens, umgerechnet in Prozent der (kachelgroßen) Zeichnung. */
const shift = (x: number, y: number) => `translate(${x * 0.39}%, ${y * 0.39}%)`
const mix = (a: number, b: number, v: number) => a + (b - a) * v

/** Bewegung entlang einer Feder. Ausgangspunkt ist immer das erste Bild (`fill: both`). */
function spring(el: Element, frame: (v: number) => Keyframe, o: { delay?: number; response: number; damping?: number }): Animation {
  const k = springKeys(o.response, o.damping)
  return el.animate(k.values.map(frame), { duration: k.duration * 1000, delay: o.delay ?? 0, fill: 'both', easing: 'linear' })
}

const BOW = 'M88 84H120a22 22 0 0 1 0 44H88', LEG = 'M112 128L144 156'
/** Die beweglichen Teile des Zeichens, in der Reihenfolge, in der sie übereinander liegen. */
function mark(logo: Element) {
  const roofL = part(logo, [30, 36, 88, 68], 'M48 52H96', 'sp-t'), roofR = part(logo, [88, 36, 146, 68], 'M80 52H128', 'sp-t')
  const bow = part(logo, [104, 60, 170, 176], BOW, 'sp-r')
  const leg = part(logo, [104, 124, 176, 176], LEG, 'sp-r')
  const stem = part(logo, [72, 52, 104, 176], 'M88 52V152', 'sp-t')
  return { roofL, roofR, bow, leg, stem }
}

function chime(at: number): void {
  try {
    const a = new AudioContext()
    const start = a.currentTime + at / 1000
    for (const [f, d] of [[659.3, 0], [987.8, 0.07]] as const) {
      const o = a.createOscillator(), g = a.createGain()
      o.type = 'sine'; o.frequency.value = f
      g.gain.setValueAtTime(0, start + d); g.gain.linearRampToValueAtTime(0.035, start + d + 0.012); g.gain.exponentialRampToValueAtTime(0.0001, start + d + 0.55)
      o.connect(g).connect(a.destination); o.start(start + d); o.stop(start + d + 0.6)
    }
    setTimeout(() => void a.close().catch(() => {}), at + 1200)
  } catch { /* Ohne Tonausgabe bleibt es still. */ }
}

export function playSplash(o: { mode: Exclude<SplashMode, 'off'>; sound: boolean; news?: string }): Splash {
  const T = TIMES[o.mode]
  const en = document.documentElement.lang === 'en'
  const full = o.mode === 'full'
  const box = document.createElement('div')
  box.id = 'splash'
  box.dataset.mode = o.mode
  box.setAttribute('role', 'status')
  box.setAttribute('aria-label', en ? 'TRM-Craft is starting' : 'TRM-Craft startet')
  const bg = div('sp-bg', box)
  const logo = div('sp-logo', box)
  const soft = full ? div('sp-soft', logo, TILE) : null
  const tile = div('', logo, TILE)
  // Kurz: das fertige Zeichen als eine Zeichnung. Nur die volle Fassung braucht bewegliche Teile.
  if (!full) tile.firstElementChild!.insertAdjacentHTML('beforeend', `<g transform="translate(100 100) scale(.78) translate(-96 -104)" fill="none" stroke-width="20" stroke-linecap="round" stroke-linejoin="round"><path d="${BOW}" stroke="url(#sp-r)"/><path d="${LEG}" stroke="url(#sp-r)"/><path d="M48 52H128M88 52V152" stroke="url(#sp-t)"/></g>`)
  const parts = full ? mark(logo) : null
  const sheen = div('sp-sheen', logo, '<i></i>').firstElementChild!
  const text = div('sp-text', box, full ? `<span>TRM</span><span>-</span><span>Craft</span><div class="sp-by">${o.news ? `${en ? 'New in version' : 'Neu in Version'} ${o.news}` : (en ? 'by TRMservices' : 'von TRMservices')}</div>` : '')
  const wait = div('sp-wait', box, `<span>${en ? 'Checking your servers …' : 'Server werden geprüft …'}</span><div><b></b></div>`)
  const bar = wait.querySelector('b')!
  document.body.appendChild(box)

  let drawn = () => {}
  const drawnP = new Promise<void>((r) => { drawn = r })
  const timers: ReturnType<typeof setTimeout>[] = []
  const later = (ms: number, fn: () => void) => { timers.push(setTimeout(fn, ms)) }
  if (parts) {
    const { roofL, roofR, bow, leg, stem } = parts
    spring(tile, (v) => ({ opacity: Math.min(1, v * 1.3), transform: `scale(${mix(0.86, 1, v)})` }), { response: 0.42 })
    soft!.animate([{ opacity: 0, transform: 'scale(.9)' }, { opacity: 0.9, offset: 0.35 }, { opacity: 0, transform: 'scale(1)' }], { duration: 420, fill: 'both', easing: 'ease-out' })
    spring(roofL, (v) => ({ transform: shift(mix(56, 0, v), 0) }), { delay: T.roof, response: 0.36 })
    spring(roofR, (v) => ({ transform: shift(mix(-56, 0, v), 0) }), { delay: T.roof, response: 0.36 })
    // Vorher liegt der Stamm ganz hinter dem Dach. Sein rundes Ende darf dort nicht hervorschauen.
    spring(stem, (v) => ({ opacity: v > 0 ? 1 : 0, transform: shift(0, mix(-112, 0, v)) }), { delay: T.stem, response: 0.38 })
    spring(bow, (v) => ({ transform: shift(mix(-62, 0, v), 0) }), { delay: T.bow, response: 0.36 })
    // Nur das Bein darf leicht nachfedern.
    spring(leg, (v) => ({ transform: shift(mix(-54, 0, v), mix(-47, 0, v)) }), { delay: T.leg, response: 0.34, damping: 0.72 })
    text.querySelectorAll('span, .sp-by').forEach((e, i) => spring(e, (v) => ({ opacity: Math.min(1, v), transform: `translateY(${mix(12, 0, v)}px)` }), { delay: T.text + i * 55, response: 0.4 }))
    if (o.sound) chime(T.bow)
  } else {
    drawn()
    if (o.sound && o.mode === 'short') chime(60)
  }
  if (o.mode !== 'fade') sheen.animate([{ transform: 'translateX(-120%) rotate(18deg)', opacity: 1 }, { transform: 'translateX(340%) rotate(18deg)', opacity: 1 }], { duration: full ? 560 : 460, delay: T.sheen, easing: 'cubic-bezier(.35,.1,.3,1)', fill: 'backwards' })
  if (full) later(T.drawn, drawn)

  let isReady = false, held = !full, gone = false
  const go = () => { if (isReady && held && !gone) { gone = true; leave() } }
  const skip = () => { held = true; drawn(); go() }
  if (full) later(T.hold, () => { held = true; go() })
  later(T.hold + TIMES.waiting, () => { if (!isReady) wait.dataset.on = '' })
  const onKey = (e: KeyboardEvent) => { if (!['Shift', 'Control', 'Alt', 'Meta'].includes(e.key)) skip() }
  window.addEventListener('keydown', onKey, true)
  box.addEventListener('pointerdown', skip)

  function leave(): void {
    timers.forEach(clearTimeout)
    window.removeEventListener('keydown', onKey, true)
    delete wait.dataset.on
    // Ab jetzt ist die App bedienbar, das Startbild liegt nur noch als Bild darüber.
    box.dataset.open = ''
    window.dispatchEvent(new Event('trm:splash-open'))
    if (full) fly(); else firstFrame(() => { setTimeout(fly, T.hold) }, 400)
  }
  function fly(): void {
    const out = (e: Element, ms: number) => e.animate([{ opacity: getComputedStyle(e).opacity }, { opacity: 0 }], { duration: ms, fill: 'forwards', easing: 'ease-out' })
    const target = document.querySelector<HTMLElement>('[data-brand-logo]')
    const end = () => { if (!box.isConnected) return; if (target) target.style.opacity = ''; box.remove(); window.dispatchEvent(new Event('trm:splash-done')) }
    out(text, 140)
    if (o.mode === 'fade' || !target) { out(logo, 200); out(bg, 220).finished.then(end, end); setTimeout(end, 600); return }
    out(bg, 300)
    // Messen, wo das Logo der Seitenleiste wirklich steht, und dieselbe Form dorthin fliegen lassen.
    const a = logo.getBoundingClientRect(), b = target.getBoundingClientRect()
    const k = a.width / (logo.offsetWidth || a.width) || 1
    const [dx, dy, s] = [(b.left - a.left) / k, (b.top - a.top) / k, b.width / a.width]
    target.style.opacity = '0'
    const flight = spring(logo, (v) => ({ transform: `translate(${dx * v}px, ${dy * v}px) scale(${mix(1, s, v)})` }), { response: TIMES.fly / 1350 })
    // Der Inhalt kommt gestaffelt dazu.
    ;[document.querySelector('nav'), document.querySelector('main'), document.querySelector('[data-titlebar]')].forEach((e, i) => e?.animate([{ opacity: 0, transform: 'translateY(8px)' }, { opacity: 1, transform: 'none' }], { duration: 300, delay: 40 + i * 50, fill: 'backwards', easing: 'cubic-bezier(.2,.8,.2,1)' }))
    flight.finished.then(end, end)
    setTimeout(end, TIMES.fly + 500)
  }

  return {
    drawn: drawnP,
    ready() { bar.style.transform = 'scaleX(1)'; if (!isReady) { isReady = true; go() } },
    progress(v) { bar.style.transform = `scaleX(${v})` },
    fail(t) { timers.forEach(clearTimeout); wait.dataset.on = ''; wait.querySelector('span')!.textContent = t; bar.parentElement!.remove() },
  }
}
