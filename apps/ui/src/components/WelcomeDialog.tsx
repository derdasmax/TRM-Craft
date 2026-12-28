import { useEffect, useState } from 'react'
import { invoke } from '../lib/bridge'
import { useT } from '../lib/i18n'
import { useStore } from '../lib/store'
import { Changelog } from './Changelog'
import { Logo } from './Logo'
import { Button, Dialog } from './ui'

const KEY = 'trm.lastVersion'

/** Zeigt nach einem Update einmal die Neuerungen der jetzt laufenden Version. */
export function WelcomeDialog() {
  const t = useT()
  const version = useStore((s) => s.info?.version)
  const [notes, setNotes] = useState<string | null>(null)
  useEffect(() => {
    if (!version) return
    let last: string | null = null
    try { last = localStorage.getItem(KEY); localStorage.setItem(KEY, version) } catch { /* ignorieren */ }
    if (!last || last === version) return
    invoke('updater.releases').then((r) => setNotes(r.find((x) => x.version === version)?.notes ?? '')).catch(() => {})
  }, [version])
  if (notes === null) return null
  const close = () => setNotes(null)
  return (
    <Dialog label={t('uc.welcome', { v: version ?? '' })} onClose={close} width={470} data-welcome="">
      <div className="px-7 pb-4 pt-7"><Logo size={46} id="welcome" /><h2 className="mt-4 text-[24px] font-bold leading-tight tracking-[-0.022em]">{t('uc.welcome', { v: version ?? '' })}</h2><p className="mt-1 text-[13.5px] text-muted">{t('uc.welcome.sub')}</p></div>
      <div className="min-h-0 flex-1 overflow-y-auto px-7"><Changelog notes={notes} /></div>
      <div className="flex justify-end px-7 py-5"><Button data-autofocus onClick={close}>{t('uc.welcome.ok')}</Button></div>
    </Dialog>
  )
}
