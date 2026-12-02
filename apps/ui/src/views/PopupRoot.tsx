import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { invoke, onEvent } from '../lib/bridge'
import { useStore } from '../lib/store'

export const popupParams = () => { const q = new URLSearchParams(location.search); return { view: q.get('view') as 'menu' | 'flyout' | null, mat: q.get('mat') === '1' } }

/** Gemeinsame Hülle für Tray-Menü und Schnellansicht: Thema, Einblendung, Esc, Größenmeldung an das Fenster. */
export function PopupRoot({ children, onShown }: { children: ReactNode; onShown?: () => void }) {
  const { mat } = popupParams()
  const init = useStore((s) => s.init)
  const { theme, accent, language, ui } = useStore((s) => s.settings)
  const [shown, setShown] = useState(0)
  const box = useRef<HTMLDivElement>(null)
  useEffect(() => { void init() }, [init])
  useEffect(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)')
    const apply = () => { document.documentElement.dataset.theme = theme === 'system' ? (mq.matches ? 'dark' : 'light') : theme }
    apply(); mq.addEventListener('change', apply)
    return () => mq.removeEventListener('change', apply)
  }, [theme])
  useEffect(() => { document.documentElement.dataset.accent = accent; document.documentElement.lang = language; document.documentElement.dataset.motion = ui.animations }, [accent, language, ui.animations])
  useEffect(() => { document.documentElement.dataset.popup = mat ? 'mica' : 'plain' }, [mat])
  useEffect(() => onEvent('popup.shown', () => setShown((n) => n + 1)), [])
  // Erst nach dem Neuaufbau (key) den Fokus setzen, sonst geht er mit den alten Elementen verloren.
  useEffect(() => { onShown?.() }, [shown, onShown])
  useEffect(() => {
    const k = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.preventDefault(); void invoke('popup.close') } }
    window.addEventListener('keydown', k); return () => window.removeEventListener('keydown', k)
  }, [])
  // Höhe des Inhalts an den Hauptprozess melden (ohne Rand für den Schatten im Fallback ist pad = 0).
  useLayoutEffect(() => {
    const el = box.current; if (!el) return
    const send = () => void invoke('popup.resize', { height: Math.ceil(el.getBoundingClientRect().height) + (mat ? 0 : 20) }).catch(() => {})
    send(); const ro = new ResizeObserver(send); ro.observe(el)
    return () => ro.disconnect()
  }, [mat])
  return (
    <div className={mat ? 'h-screen' : 'h-screen p-[10px]'} data-popup-root>
      <div ref={box} className={`popup-surface ${mat ? 'popup-mica' : 'popup-plain'} select-none`}><div key={shown} className="popup-in">{children}</div></div>
    </div>
  )
}
