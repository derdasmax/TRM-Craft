import './splash.css'
import type {} from './lib/bridge'
import { firstFrame, playSplash, type Splash } from './splash'

export type SplashMode = 'full' | 'short' | 'fade' | 'off'
interface Facts { splash?: 'full' | 'short' | 'off'; motion?: 'full' | 'reduced' | 'off'; hidden?: boolean; version?: string; lastVersion: string | null; reducedMotion: boolean }

/** Ganz beim ersten Start und nach einem Update, sonst kurz. Wer weniger Bewegung will, bekommt nur eine Blende. */
export function splashMode(f: Facts): SplashMode {
  if (f.hidden || f.splash === 'off' || f.motion === 'off') return 'off'
  if (f.reducedMotion || f.motion === 'reduced') return 'fade'
  return f.splash !== 'short' && f.lastVersion !== (f.version ?? '') ? 'full' : 'short'
}

/** Meldet dem Programm, dass etwas zu sehen ist: Erst dann erscheint das Fenster. Ohne die große Brücke, damit das erste Bild nicht wartet. */
function sayReady(): void {
  const call = window.trm ? window.trm.invoke('window.uiReady') : window.__TAURI__?.core.invoke('trm_invoke', { command: 'window.uiReady', args: null })
  void call?.catch(() => {})
}
function lastVersion(): string | null { try { return localStorage.getItem('trm.lastVersion') } catch { return null } }

export function boot(): void {
  const root = document.getElementById('root')!
  const html = document.documentElement
  const b = window.__TRM_BOOT__ ?? {}
  const view = new URLSearchParams(location.search).get('view')
  const dark = b.theme === 'system' || !b.theme ? window.matchMedia('(prefers-color-scheme: dark)').matches : b.theme === 'dark'
  html.dataset.theme ??= dark ? 'dark' : 'light'
  html.dataset.accent ??= 'emerald'
  html.lang = b.language ?? 'de'
  if (b.gpu === false) html.dataset.glass = '0'
  if (view === 'menu' || view === 'flyout') { void import('./views/popup').then((m) => m.start(root, view)); return }

  const last = lastVersion()
  const mode = splashMode({ ...b, lastVersion: last, reducedMotion: window.matchMedia('(prefers-reduced-motion: reduce)').matches })
  const app = import('./start')
  if (mode === 'off') {
    void app.then((m) => m.start(root, () => {}))
    firstFrame(sayReady)
    return
  }
  root.replaceChildren()
  const make = () => playSplash({ mode, sound: b.sound === true, news: last && last !== b.version ? b.version : undefined })
  const lost = (splash: Splash) => () => {
    // Ohne Oberfläche hilft nur ein klarer Hinweis. Das passiert, wenn Dateien der Installation fehlen.
    splash.fail(html.lang === 'en' ? 'TRM-Craft could not load. Please reinstall it.' : 'TRM-Craft konnte nicht geladen werden. Bitte installiere es neu.')
  }
  if (mode === 'full') {
    const splash = make()
    firstFrame(sayReady)
    void app.then(async (m) => {
      splash.progress(0.45)
      void m.preload()
      // Das Zeichnen der Oberfläche braucht den Hauptfaden. Es wartet deshalb, bis das Logo steht.
      await splash.drawn
      m.start(root, () => splash.ready())
      splash.progress(0.75)
    }).catch(lost(splash))
    return
  }
  // Unter Windows zeichnet WebView2 in eigenen Prozessen: Das Fenster geht sofort mit dem Logo auf, die App baut sich dahinter auf.
  // Unter Linux bremst ein offenes Fenster das erste Zeichnen (gemessen), deshalb dort andersherum.
  // Kurz: Zuerst baut sich die Oberfläche auf (meist gut 100 ms), dann kommt das Logo darüber und das Fenster geht auf.
  // So kostet das Startbild keine Zeit. Dauert es länger, erscheint das Logo nach 250 ms allein.
  let splash: Splash | undefined
  const show = () => { if (!splash) { splash = make(); setTimeout(sayReady, 0) } return splash }
  if (navigator.userAgent.includes('Windows')) show(); else setTimeout(show, 250)
  void app.then((m) => { void m.preload(); m.start(root, () => show().ready()) }).catch(() => lost(show())())
}
