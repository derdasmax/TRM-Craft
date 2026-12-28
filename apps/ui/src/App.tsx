import { ErrorBoundary } from './components/ErrorBoundary'
import { copyText } from './lib/clipboard'
import { AnimatePresence, MotionConfig, motion } from 'framer-motion'
import { useEffect, useState } from 'react'
import { SystemNotices } from './components/SystemSection'
import { Onboarding } from './components/Onboarding'
import { Sidebar } from './components/Sidebar'
import { TitleBar } from './components/TitleBar'
import { WelcomeDialog } from './components/WelcomeDialog'
import { AskDialog } from './components/AskDialog'
import { CrashDialog } from './components/CrashDialog'
import { UpdateDialog } from './components/UpdateDialog'
import { Dashboard } from './pages/Dashboard'
import { UpdatesPage } from './pages/Updates'
import { Settings } from './pages/Settings'
import { ProblemsPage } from './pages/Problems'
import { DiagnosePage } from './pages/Diagnose'
import { StoragePage } from './pages/Storage'
import { SecurityPage } from './pages/Security'
import { ProblemCard } from './components/ProblemParts'
import { ServerPage } from './pages/ServerPage'
import { Wizard } from './components/Wizard'
import { CommandPalette } from './components/CommandPalette'
import { ErrorState, Skeleton } from './components/LoadState'
import { useBlankGuard } from './lib/blankGuard'
import { captureFlickerReport } from './lib/flickerReport'
import { invoke } from './lib/bridge'
import { RenderDebugOverlay } from './lib/renderDebug'
import { useStore } from './lib/store'

function useTheme() {
  const { theme, accent, language, calmMode, ui } = useStore((s) => s.settings)
  useEffect(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)')
    const apply = () => {
      document.documentElement.dataset.theme = theme === 'system' ? (mq.matches ? 'dark' : 'light') : theme
    }
    apply()
    mq.addEventListener('change', apply)
    return () => mq.removeEventListener('change', apply)
  }, [theme])
  useEffect(() => { document.documentElement.dataset.accent = accent }, [accent])
  useEffect(() => { document.documentElement.lang = language }, [language])
  useEffect(() => { document.documentElement.dataset.calm = calmMode ? '1' : '0' }, [calmMode])
  useEffect(() => { document.documentElement.dataset.compact = ui.compact ? '1' : '0'; document.documentElement.dataset.motion = ui.animations; document.body.style.zoom = String(ui.fontScale) }, [ui.compact, ui.animations, ui.fontScale])
}

/** Wird gezeigt, solange die App startet. Nie ein leeres Fenster: Nach spätestens 10 s steht hier Inhalt oder ein Fehler. */
function BootScreen() {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-6 p-10" data-boot>
      <div className="font-display text-[22px] font-semibold tracking-tight">TRM-Craft</div>
      <div className="w-full max-w-sm"><Skeleton rows={3} /></div>
      <p className="text-[13px] text-muted">Wird gestartet …</p>
    </div>
  )
}

export default function App() {
  const ready = useStore((s) => s.ready)
  const init = useStore((s) => s.init)
  const page = useStore((s) => s.page)
  const tab = useStore((s) => s.serverTab)
  const wizardOpen = useStore((s) => s.wizardOpen)
  const toast = useStore((s) => s.toast)
  const bootError = useStore((s) => s.bootError)
  const loadCore = useStore((s) => s.loadCore)
  // Wächter: Bleibt eine Seite leer, wird sie einmal neu aufgebaut und sonst als Fehler angezeigt.
  const [pageKey, setPageKey] = useState(0)
  const [blank, setBlank] = useState<string | null>(null)
  useEffect(() => { setBlank(null) }, [page, tab])
  useBlankGuard(`${page}:${tab}`, ready, (stage, why) => { if (stage === 'retry') setPageKey((k) => k + 1); else setBlank(why) })
  const onboardingDone = useStore((s) => s.settings.onboardingDone)
  useEffect(() => { void init() }, [init])
  // Gesundheitsampel alle 15 s auffrischen (nur wenn die App sichtbar ist).
  useEffect(() => { if (!ready) return; const load = () => { if (!document.hidden) void useStore.getState().loadHealth() }; load(); const i = setInterval(load, 15_000); return () => clearInterval(i) }, [ready])
  const paletteOpen = useStore((s) => s.paletteOpen)
  // Globale Tastenkürzel: Strg+K Befehlspalette, Strg+N neuer Server, Strg+, Einstellungen.
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return
      const st = useStore.getState()
      // Strg+Umschalt+F: Flacker-Bericht (10 s aufzeichnen und in die Zwischenablage kopieren), von jeder Seite aus.
      if (e.shiftKey && e.key.toLowerCase() === 'f') {
        e.preventDefault()
        st.notify('Aufzeichnung läuft (10 s) …')
        void captureFlickerReport().then((r) => copyText(r)).then(() => useStore.getState().notify('Bericht in der Zwischenablage. Im Chat einfügen.')).catch(() => useStore.getState().notify('Der Bericht konnte nicht erstellt werden.'))
        return
      }
      if (e.key.toLowerCase() === 'k') { e.preventDefault(); st.setPalette(!st.paletteOpen) }
      else if (e.key.toLowerCase() === 'n' && !e.shiftKey) { e.preventDefault(); st.setWizard(true) }
      else if (e.key === ',') { e.preventDefault(); st.setPage('settings') }
    }
    window.addEventListener('keydown', on)
    return () => window.removeEventListener('keydown', on)
  }, [])
  useTheme()
  // Meldet dem Hauptprozess, dass die Oberfläche steht. Erst dann blendet er das Fenster ein (kein leerer Frame beim Start).
  useEffect(() => {
    let sent = false
    const tell = () => { if (!sent) { sent = true; void invoke('window.uiReady').catch(() => {}) } }
    const id = requestAnimationFrame(() => requestAnimationFrame(tell))
    // Manche Webansichten zeichnen in einem verborgenen Fenster nichts, dann käme das Signal nie.
    const timer = setTimeout(tell, 80)
    return () => { cancelAnimationFrame(id); clearTimeout(timer) }
  }, [])
  useEffect(() => { if (!ready) return; const id = setTimeout(() => void invoke('window.usable').catch(() => {}), 0); return () => clearTimeout(id) }, [ready])
  if (!ready) return <BootScreen />
  return (
    // reducedMotion="user": Bewegung entfällt bei aktivierter Systemeinstellung
    <MotionConfig reducedMotion="user">
      <div className="flex h-full flex-col">
        <ErrorBoundary variant="inline" fallback={<header className="drag h-10 shrink-0" />}><TitleBar /></ErrorBoundary>
        <div className="flex min-h-0 flex-1">
          <ErrorBoundary variant="inline" fallback={<nav className="w-[220px] shrink-0" />}><Sidebar /></ErrorBoundary>
          <main className="min-w-0 flex-1 overflow-y-auto">
            {/* Seitenübergang per CSS (.page-in): Er kann den Inhalt höchstens 180 ms verzögern und nie unsichtbar hängen lassen. */}
            <div key={`${page}:${pageKey}`} data-page={page} data-tab={page === 'server' ? tab : undefined} className="page-in min-h-full">
              {bootError && (page === 'dashboard' || page === 'server') && <div className="px-8 pt-8"><ErrorState title="Die Serverliste konnte nicht geladen werden" message={bootError} onRetry={() => void loadCore()} /></div>}
              {onboardingDone && <ErrorBoundary variant="inline"><SystemNotices /></ErrorBoundary>}
              <ErrorBoundary variant="page" resetKey={`${page}:${tab}`}>
                {blank ? <div className="p-10"><ErrorState title="Diese Seite ist leer geblieben" message={`Die Seite konnte nicht angezeigt werden (${blank}). Die Ursache steht im Protokoll (Einstellungen → Protokolle öffnen).`} onRetry={() => { setBlank(null); setPageKey((k) => k + 1) }} /></div>
                  : page === 'dashboard' ? <Dashboard /> : page === 'server' ? <ServerPage /> : page === 'updates' ? <UpdatesPage /> : page === 'problems' ? <ProblemsPage /> : page === 'diagnose' ? <DiagnosePage /> : page === 'storage' ? <StoragePage /> : page === 'security' ? <SecurityPage /> : <Settings />}
              </ErrorBoundary>
            </div>
          </main>
        </div>
        {/* Ohne Ausblenden: In der Webansicht wurde die Ausblend-Animation nicht immer fertig, der Dialog blieb unsichtbar liegen. */}
        {!onboardingDone && <Onboarding />}
        <AskDialog />
        <RenderDebugOverlay />
        <ErrorBoundary variant="inline"><ProblemCard /></ErrorBoundary>
        {onboardingDone && <UpdateDialog />}
        {onboardingDone && <WelcomeDialog />}
        {onboardingDone && <ErrorBoundary variant="inline"><CrashDialog /></ErrorBoundary>}
        <ErrorBoundary onClose={() => useStore.getState().setWizard(false)}>{wizardOpen && <Wizard />}</ErrorBoundary>
        <ErrorBoundary onClose={() => useStore.getState().setPalette(false)}>{paletteOpen && <CommandPalette />}</ErrorBoundary>
        <AnimatePresence>
          {toast && (
            <motion.div key={toast} role="status" initial={{ opacity: 0, y: 12 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: 8 }} transition={{ duration: 0.2, ease: [0.23, 1, 0.32, 1] }} className="glass fixed bottom-6 left-1/2 z-50 max-w-md -translate-x-1/2 rounded-ctl px-4 py-3 text-[13px]">{toast}</motion.div>
          )}
        </AnimatePresence>
      </div>
    </MotionConfig>
  )
}
