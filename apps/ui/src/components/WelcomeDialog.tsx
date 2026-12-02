import { motion, useReducedMotion } from 'framer-motion'
import { useEscape } from '../lib/useEscape'
import { Sparkles } from 'lucide-react'
import { useEffect, useState } from 'react'
import { Button } from './ui'
import { Aurora, Changelog } from './UpdateDialog'
import { invoke } from '../lib/bridge'
import { useT } from '../lib/i18n'
import { useStore } from '../lib/store'

const KEY = 'trm.lastVersion'

/** Zeigt nach einem Update einmal die Neuerungen der jetzt laufenden Version. */
export function WelcomeDialog() {
  const t = useT()
  const still = !!useReducedMotion()
  const version = useStore((s) => s.info?.version)
  const [notes, setNotes] = useState<string | null>(null)

  useEffect(() => {
    if (!version) return
    let last: string | null = null
    try { last = localStorage.getItem(KEY); localStorage.setItem(KEY, version) } catch { /* ignorieren */ }
    if (!last || last === version) return
    invoke('updater.releases').then((r) => setNotes(r.find((x) => x.version === version)?.notes ?? '')).catch(() => {})
  }, [version])

  useEscape(() => setNotes(null), notes !== null)
  if (notes === null) return null
  return (
    <motion.div className="fixed inset-0 z-50 grid place-items-center bg-bg/70 p-6 backdrop-blur-md" initial={{ opacity: 0 }} animate={{ opacity: 1 }}>
      <motion.div role="dialog" aria-modal="true" className="glass relative flex max-h-[80vh] w-full max-w-md flex-col overflow-hidden rounded-card p-7" initial={{ opacity: 0, scale: 0.95, y: 12 }} animate={{ opacity: 1, scale: 1, y: 0 }} transition={{ duration: 0.4, ease: [0.23, 1, 0.32, 1] }}>
        <Aurora still={still} />
        <div className="relative flex min-h-0 flex-col">
          <span className="mb-3 grid h-11 w-11 place-items-center rounded-full bg-accent/15 text-accent"><Sparkles size={20} strokeWidth={1.75} /></span>
          <h2 className="font-display text-[22px] font-semibold">{t('uc.welcome', { v: version ?? '' })}</h2>
          <p className="mb-4 text-[13px] text-muted">{t('uc.welcome.sub')}</p>
          <div className="min-h-0 flex-1 overflow-y-auto"><Changelog notes={notes} /></div>
          <Button className="mt-5 self-end" onClick={() => setNotes(null)}>{t('uc.welcome.ok')}</Button>
        </div>
      </motion.div>
    </motion.div>
  )
}
