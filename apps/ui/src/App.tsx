import clsx from 'clsx'
import { Suspense, useCallback, useEffect, useRef, useState, type ReactNode } from 'react'
import { AskDialog } from './components/AskDialog'
import { ErrorBoundary } from './components/ErrorBoundary'
import { ErrorState, Skeleton } from './components/LoadState'
import { Sidebar } from './components/Sidebar'
import { TitleBar } from './components/TitleBar'
import { Dashboard } from './pages/Dashboard'
import { useBlankGuard } from './lib/blankGuard'
import { invoke } from './lib/bridge'
import { copyText } from './lib/clipboard'
import { LazyHost, lazyRetry, preloadLazy } from './lib/lazy'
import { usePresence } from './lib/presence'
import { usePoll } from './lib/poll'
import { RenderDebugOverlay } from './lib/renderDebug'
import { toggleShell, useShell } from './lib/shell'
import { useStore, type Page } from './lib/store'
import { EscapeWhileLoading } from './lib/useEscape'

// Das Dashboard ist sofort da, alles andere kommt erst bei Bedarf dazu (und im Leerlauf nach dem Start schon einmal vorab).
const PAGES: Record<Exclude<Page, 'dashboard'>, ReturnType<typeof lazyRetry>> = {
  server: lazyRetry(() => import('./pages/ServerPage').then((m) => ({ default: m.ServerPage }))),
  problems: lazyRetry(() => import('./pages/Problems').then((m) => ({ default: m.ProblemsPage }))),
  network: lazyRetry(() => import('./pages/Network').then((m) => ({ default: m.NetworkPage }))),
  updates: lazyRetry(() => import('./pages/Updates').then((m) => ({ default: m.UpdatesPage }))),
  mods: lazyRetry(() => import('./pages/Mods').then((m) => ({ default: m.ModsPage }))),
  statistics: lazyRetry(() => import('./pages/Statistics').then((m) => ({ default: m.StatisticsPage }))),
  settings: lazyRetry(() => import('./pages/Settings').then((m) => ({ default: m.Settings }))),
  diagnose: lazyRetry(() => import('./pages/Diagnose').then((m) => ({ default: m.DiagnosePage }))),
  storage: lazyRetry(() => import('./pages/Storage').then((m) => ({ default: m.StoragePage }))),
  security: lazyRetry(() => import('./pages/Security').then((m) => ({ default: m.SecurityPage }))),
}
const Wizard = lazyRetry(() => import('./components/Wizard').then((m) => ({ default: m.Wizard })))
const Palette = lazyRetry(() => import('./components/CommandPalette').then((m) => ({ default: m.CommandPalette })))
const Onboarding = lazyRetry(() => import('./components/Onboarding').then((m) => ({ default: m.Onboarding })))
const ImportDialog = lazyRetry(() => import('./components/ImportDialog').then((m) => ({ default: m.ImportDialog })))
const ModpackDialog = lazyRetry(() => import('./components/ModpackDialog').then((m) => ({ default: m.ModpackDialog })))
// Hinweise, die sich selbst melden (Update, Neuerungen, Absturz, Problem). Sie dürfen einen Moment später kommen.
const Notices = lazyRetry(() => import('./components/Notices').then((m) => ({ default: m.Notices })))
const SystemNotices = lazyRetry(() => import('./components/SystemSection').then((m) => ({ default: m.SystemNotices })))

function useTheme() {
  const { theme, accent, language, calmMode, hardwareAcceleration, ui } = useStore((s) => s.settings)
  useEffect(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)')
    const apply = () => { document.documentElement.dataset.theme = theme === 'system' ? (mq.matches ? 'dark' : 'light') : theme }
    apply()
    mq.addEventListener('change', apply)
    return () => mq.removeEventListener('change', apply)
  }, [theme])
  useEffect(() => {
    const root = document.documentElement
    root.dataset.accent = accent
    root.lang = language
    root.dataset.calm = calmMode ? '1' : '0'
    root.dataset.compact = ui.compact ? '1' : '0'
    root.dataset.motion = ui.animations
    document.body.style.zoom = String(ui.fontScale)
  }, [accent, language, calmMode, ui.compact, ui.animations, ui.fontScale])
  // Weichzeichner nur, wenn eine Grafikkarte ihn übernimmt und niemand weniger Transparenz will. Sonst fast deckende Flächen.
  useEffect(() => {
    const mq = window.matchMedia('(prefers-reduced-transparency: reduce)')
    const apply = () => { document.documentElement.dataset.glass = mq.matches || calmMode || !hardwareAcceleration || window.__TRM_BOOT__?.gpu === false ? '0' : '1' }
    apply()
    mq.addEventListener('change', apply)
    return () => mq.removeEventListener('change', apply)
  }, [calmMode, hardwareAcceleration])
}

/** Globale Tastenkürzel: Strg+K Suche, Strg+N neuer Server, Strg+B Seitenleiste, Strg+, Einstellungen. */
function useShortcuts() {
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return
      const st = useStore.getState()
      const k = e.key.toLowerCase()
      // Strg+Umschalt+F: Flacker-Bericht (10 s aufzeichnen und in die Zwischenablage kopieren), von jeder Seite aus.
      if (e.shiftKey && k === 'f') {
        e.preventDefault()
        st.notify('Aufzeichnung läuft (10 s) …')
        void import('./lib/flickerReport').then((m) => m.captureFlickerReport()).then((r) => copyText(r)).then(() => useStore.getState().notify('Bericht in der Zwischenablage. Im Chat einfügen.')).catch(() => useStore.getState().notify('Der Bericht konnte nicht erstellt werden.'))
      } else if (e.shiftKey) return
      else if (k === 'k') { e.preventDefault(); st.setPalette(!st.paletteOpen) }
      else if (k === 'n') { e.preventDefault(); st.setWizard(true) }
      else if (k === 'b') { e.preventDefault(); toggleShell() }
      else if (e.key === ',') { e.preventDefault(); st.setPage('settings') }
    }
    window.addEventListener('keydown', on)
    return () => window.removeEventListener('keydown', on)
  }, [])
}

function Toast() {
  const toast = useStore((s) => s.toast)
  const { mounted, closing } = usePresence(!!toast, 160)
  const last = useRef(toast)
  if (toast) last.current = toast
  if (!mounted || !last.current) return null
  return <div key={last.current.id} role="status" data-toast className={clsx('mat-pop fixed bottom-6 left-1/2 z-[70] w-max max-w-[min(460px,calc(100vw-40px))] rounded-[18px] px-5 py-3 text-[13.5px] font-medium leading-snug', closing ? 'toast-out' : 'toast')}>{last.current.text}</div>
}

/** Wird gezeigt, solange die App lädt und kein Startbild zu sehen ist. Nie ein leeres Fenster. */
function BootScreen() {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-6 p-10" data-boot>
      <div className="t-head">TRM-Craft</div>
      <div className="w-full max-w-sm"><Skeleton rows={3} /></div>
      <p className="text-[13px] text-muted">Wird gestartet …</p>
    </div>
  )
}

const Later = ({ children, wait = null }: { children: ReactNode; wait?: ReactNode }) => <Suspense fallback={wait}>{children}</Suspense>

/** Dialog, dessen Code erst geladen wird. Esc gilt schon währenddessen, sonst ginge er danach trotzdem auf. */
const LaterDialog = ({ children, onClose }: { children: ReactNode; onClose: () => void }) => <Suspense fallback={<EscapeWhileLoading onClose={onClose} />}>{children}</Suspense>

export default function App() {
  const ready = useStore((s) => s.ready)
  const init = useStore((s) => s.init)
  const page = useStore((s) => s.page)
  const tab = useStore((s) => s.serverTab)
  const selected = useStore((s) => s.selected)
  const wizardOpen = useStore((s) => s.wizardOpen)
  const paletteOpen = useStore((s) => s.paletteOpen)
  const packOpen = useStore((s) => s.packOpen)
  const importOpen = useStore((s) => s.importOpen)
  const bootError = useStore((s) => s.bootError)
  const loadCore = useStore((s) => s.loadCore)
  const onboardingDone = useStore((s) => s.settings.onboardingDone)
  const scroller = useRef<HTMLElement>(null)
  const [scrolled, setScrolled] = useState(false)
  // Wächter: Bleibt eine Seite leer, wird sie einmal neu aufgebaut und sonst als Fehler angezeigt.
  const [pageKey, setPageKey] = useState(0)
  const [blank, setBlank] = useState<string | null>(null)
  const where = `${page}:${page === 'server' ? tab : ''}`
  // Die erste Seite steht sofort voll da: Beim Start blendet schon das Startbild über. Erst danach blenden Seiten ein.
  const [start] = useState(`${page}:${pageKey}`), [moved, setMoved] = useState(false)
  if (!moved && start !== `${page}:${pageKey}`) setMoved(true)
  useEffect(() => { setBlank(null) }, [where])
  useBlankGuard(where, ready, (stage, why) => { if (stage === 'retry') setPageKey((k) => k + 1); else setBlank(why) })
  useEffect(() => { void init() }, [init])
  // Neue Seite oder neuer Server: oben anfangen. Beim Wechsel des Reiters bleibt der Kopf der Seite stehen.
  useEffect(() => { if (scroller.current) scroller.current.scrollTop = 0; setScrolled(false) }, [page, selected])
  const onScroll = useCallback((e: React.UIEvent<HTMLElement>) => { if (e.target === e.currentTarget) setScrolled(e.currentTarget.scrollTop > 26) }, [])
  // Gesundheitsampel alle 15 s auffrischen (nur wenn die App sichtbar ist).
  usePoll(() => useStore.getState().loadHealth(), 15_000, ready, 'health')
  useShortcuts()
  useTheme()
  useShell()
  useEffect(() => {
    if (!ready) return
    window.dispatchEvent(new Event('trm:app-drawn'))
    // Bedienbar heißt: Die Seite steht, und das Startbild liegt nicht mehr davor.
    const say = () => { void invoke('window.usable').catch(() => {}) }
    const covered = !!document.querySelector('#splash:not([data-open])')
    const usable = covered ? undefined : setTimeout(say, 0)
    if (covered) window.addEventListener('trm:splash-open', say, { once: true })
    // Eine Seite lädt, sobald die Maus oder der Fokus auf ihrem Eintrag steht: Der Klick wartet auf nichts, und ungenutzte Seiten kosten keinen Speicher.
    const warm = (e: Event) => {
      const at = e.target instanceof Element ? e.target.closest<HTMLElement>('[data-nav], [data-server], [data-search]') : null
      if (!at) return
      const h = at.dataset.server ? PAGES.server : at.dataset.nav ? PAGES[at.dataset.nav as keyof typeof PAGES] : Palette
      if (h) void preloadLazy([h])
    }
    document.addEventListener('pointerover', warm, { passive: true })
    document.addEventListener('focusin', warm)
    // Die Suche ist klein und kommt meist per Tastatur: Sie liegt bereit.
    const search = setTimeout(() => { void preloadLazy([Palette]) }, 1500)
    return () => { window.removeEventListener('trm:splash-open', say); clearTimeout(usable); clearTimeout(search); document.removeEventListener('pointerover', warm); document.removeEventListener('focusin', warm) }
  }, [ready])
  if (!ready) return <BootScreen />
  return (
    <div className="flex h-full">
      <ErrorBoundary variant="inline" fallback={<nav className="w-16 shrink-0" />}><Sidebar /></ErrorBoundary>
      <div className="relative min-w-0 flex-1" data-app-content>
        <main ref={scroller} onScroll={onScroll} className="h-full overflow-y-auto overflow-x-hidden pt-[52px]">
          {/* Seitenübergang per CSS (.page-in): Er kann den Inhalt nie unsichtbar hängen lassen. */}
          <div key={`${page}:${pageKey}`} data-page={page} data-tab={page === 'server' ? tab : undefined} className={clsx('page min-h-full', moved && 'page-in')}>
            {bootError && (page === 'dashboard' || page === 'server') && <div className="page-pad"><ErrorState title="Die Serverliste konnte nicht geladen werden" message={bootError} onRetry={() => void loadCore()} /></div>}
            {onboardingDone && <ErrorBoundary variant="inline"><Later><LazyHost of={SystemNotices} /></Later></ErrorBoundary>}
            <ErrorBoundary variant="page" resetKey={where}>
              {blank ? <div className="page-pad"><ErrorState title="Diese Seite ist leer geblieben" message={`Die Seite konnte nicht angezeigt werden (${blank}). Die Ursache steht im Protokoll (Einstellungen → Protokolle öffnen).`} onRetry={() => { setBlank(null); setPageKey((k) => k + 1) }} /></div>
                : page === 'dashboard' ? (bootError ? null : <Dashboard />) : <Later wait={<div className="page-pad"><Skeleton /></div>}><LazyHost of={PAGES[page]} /></Later>}
            </ErrorBoundary>
          </div>
        </main>
        <ErrorBoundary variant="inline" fallback={<header className="drag absolute inset-x-0 top-0 h-[52px]" />}><TitleBar scrolled={scrolled} /></ErrorBoundary>
      </div>
      {!onboardingDone && <Later><LazyHost of={Onboarding} /></Later>}
      {onboardingDone && <ErrorBoundary variant="inline"><Later><LazyHost of={Notices} /></Later></ErrorBoundary>}
      <ErrorBoundary onClose={() => useStore.getState().setWizard(false)}>{wizardOpen && <LaterDialog onClose={() => useStore.getState().setWizard(false)}><LazyHost of={Wizard} /></LaterDialog>}</ErrorBoundary>
      <ErrorBoundary onClose={() => useStore.getState().setImport(false)}>{importOpen && <LaterDialog onClose={() => useStore.getState().setImport(false)}><LazyHost of={ImportDialog} onClose={() => useStore.getState().setImport(false)} /></LaterDialog>}</ErrorBoundary>
      <ErrorBoundary onClose={() => useStore.getState().setPack(false)}>{packOpen && <LaterDialog onClose={() => useStore.getState().setPack(false)}><LazyHost of={ModpackDialog} onClose={() => useStore.getState().setPack(false)} /></LaterDialog>}</ErrorBoundary>
      <ErrorBoundary onClose={() => useStore.getState().setPalette(false)}>{paletteOpen && <LaterDialog onClose={() => useStore.getState().setPalette(false)}><LazyHost of={Palette} /></LaterDialog>}</ErrorBoundary>
      <AskDialog />
      <RenderDebugOverlay />
      <Toast />
    </div>
  )
}
