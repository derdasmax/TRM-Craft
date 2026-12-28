import { CircleCheck, Undo2, X } from 'lucide-react'
import { useEffect, useState } from 'react'
import { appVersion } from '../lib/format'
import { useT } from '../lib/i18n'
import { useStore } from '../lib/store'
import { Button } from './ui'

const KEY = 'trm.lastVersion', BACK = 'trm.rolledBack'

/** Nach einem Update einmal ein kurzer Hinweis, der nichts verdeckt. Ist die neue Version nicht gestartet, steht hier auch das. */
export function UpdatedNote() {
  const t = useT()
  const version = useStore((s) => s.info?.version)
  const bad = useStore((s) => s.updater?.rolledBackFrom)
  const setPage = useStore((s) => s.setPage)
  const [show, setShow] = useState<'new' | 'back' | null>(null)
  useEffect(() => {
    if (!version) return
    let last: string | null = null
    try { last = localStorage.getItem(KEY); localStorage.setItem(KEY, version) } catch { /* ignorieren */ }
    if (last && last !== version) setShow('new')
  }, [version])
  useEffect(() => {
    if (!bad) return
    try { if (sessionStorage.getItem(BACK) === bad) return; sessionStorage.setItem(BACK, bad) } catch { /* ignorieren */ }
    setShow('back')
  }, [bad])
  useEffect(() => { if (show !== 'new') return; const h = setTimeout(() => setShow(null), 12000); return () => clearTimeout(h) }, [show])
  if (!show) return null
  const back = show === 'back'
  return (
    <aside role="status" data-updated={show} className="mat-sheet sheet-in fixed bottom-5 right-5 z-40 flex w-[360px] max-w-[calc(100vw-40px)] items-start gap-3 rounded-card p-4">
      {back ? <Undo2 size={20} strokeWidth={1.9} className="mt-0.5 shrink-0 text-warn" /> : <CircleCheck size={20} strokeWidth={1.9} className="mt-0.5 shrink-0 text-accent" />}
      <div className="min-w-0 flex-1">
        <h3 className="text-[14px] font-semibold leading-snug">{back ? t('upd.back.title') : t('upd.done', { v: appVersion(version) })}</h3>
        {back && <p className="mt-0.5 text-[12.5px] leading-snug text-muted">{t('upd.rolledBack', { v: appVersion(bad) })}</p>}
        <Button variant="plain" size="sm" className="-ml-2.5 mt-1 !h-8" onClick={() => { setShow(null); setPage('updates') }}>{t(back ? 'uc.open' : 'upd.done.more')}</Button>
      </div>
      <button aria-label={t('upd.done.close')} onClick={() => setShow(null)} className="press no-drag grid h-7 w-7 shrink-0 place-items-center rounded-full text-muted hover:bg-line/[0.08] hover:text-fg"><X size={14} strokeWidth={2.2} /></button>
    </aside>
  )
}
