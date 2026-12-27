import { usePresenceGuard } from '../lib/presence'
import { motion } from 'framer-motion'
import { Segmented, Button } from './ui'
import { accents } from '../pages/Settings'
import { useStore } from '../lib/store'
import { useT, type Key } from '../lib/i18n'
import clsx from 'clsx'
import { useEffect, useState } from 'react'
import type { SetupOs, SetupState } from '@trm/core'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'

export function Onboarding() {
  const guard = usePresenceGuard()
  const t = useT()
  const s = useStore((x) => x.settings)
  const update = useStore((x) => x.update)
  const [setup, setSetup] = useState<SetupState | null>(null)
  const [os, setOs] = useState<SetupOs | null>(null)
  const [dual, setDual] = useState(false)
  const [wrong, setWrong] = useState<string | null>(null)
  useEffect(() => { invoke('setup.state').then((x) => { setSetup(x); setOs(x.os); setDual(x.dual) }).catch(() => {}) }, [])
  const start = async () => {
    if (os && setup) {
      const r = await act(() => invoke('setup.choose', { os, dual }))
      if (!r) return
      if (r.mismatch) { setWrong(r.mismatch); return }
    }
    await update({ onboardingDone: true })
    const st = useStore.getState()
    if (dual && !setup?.shared) { st.setSettingsSection('system'); st.setPage('settings') } else if (Object.keys(st.servers).length === 0) st.setWizard(true)
  }
  return (
    <motion.div className="fixed inset-0 z-40 grid place-items-center bg-bg/80 p-6 backdrop-blur-sm" style={guard} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.2 }}>
      <motion.div role="dialog" aria-modal="true" aria-labelledby="onb-title" className="glass w-full max-w-lg rounded-card p-8" initial={{ opacity: 0, scale: 0.96, y: 8 }} animate={{ opacity: 1, scale: 1, y: 0 }} transition={{ duration: 0.28, ease: [0.23, 1, 0.32, 1] }}>
        <h2 id="onb-title" className="font-display text-[22px] font-semibold tracking-tight">{t('onb.title')}</h2>
        <p className="mt-2 text-[13.5px] leading-relaxed text-muted">{t('onb.body')}</p>
        <p className="mt-2 text-[12.5px] text-muted" data-onb-next>{t('onb.next')}</p>
        <div className="mt-6 flex flex-col gap-4">
          <Segmented id="onb-lang" value={s.language} onChange={(language) => update({ language })} options={[{ value: 'de', label: 'Deutsch' }, { value: 'en', label: 'English' }]} />
          <div className="no-drag flex gap-2">
            {accents.map((a) => (
              <button key={a} data-accent={a} aria-label={t(`accent.${a}` as Key)} aria-pressed={s.accent === a} onClick={() => update({ accent: a })} className={clsx('h-7 w-7 rounded-full bg-accent transition-transform duration-150 active:scale-90', s.accent === a && 'ring-2 ring-fg ring-offset-2 ring-offset-surface')} />
            ))}
          </div>
        </div>
        {setup && (
          <div className="mt-6">
            <div className="mb-2 text-[13px] font-medium" id="onb-os">{t('onb.os')}</div>
            <div role="radiogroup" aria-labelledby="onb-os" className="grid grid-cols-2 gap-3">
              {(['windows', 'linux'] as const).map((x) => (
                <button key={x} role="radio" aria-checked={os === x} data-os={x} onClick={() => { setOs(x); setWrong(null) }} className={clsx('no-drag hairline rounded-card p-4 text-left transition-colors', os === x ? 'bg-accent/10 ring-1 ring-accent' : 'bg-surface hover:bg-raised/60')}>
                  <span className="block font-display text-[15px] font-semibold">{x === 'windows' ? 'Windows' : 'Linux – WildOS'}</span>
                  <span className="mt-0.5 block text-[12px] text-muted">{t(x === 'windows' ? 'onb.os.windows' : 'onb.os.linux')}</span>
                  {setup.os === x && <span className="mt-2 block text-[11.5px] text-accent">{t('onb.os.detected')}{setup.distro ? `: ${setup.distro.pretty_name}` : ''}</span>}
                </button>
              ))}
            </div>
            {wrong && <div role="alert" data-os-mismatch className="mt-3 rounded-card bg-warn/10 p-3 text-[13px] leading-relaxed">{wrong}<div className="mt-2"><Button variant="ghost" onClick={() => void invoke('shell.openExternal', 'https://github.com/derdasmax/TRM-Craft/releases/latest')}>{t('onb.download')}</Button></div></div>}
            <label className="no-drag mt-4 flex items-start gap-3 text-[13px]"><input type="checkbox" checked={dual} onChange={(e) => setDual(e.target.checked)} data-dual-check className="mt-0.5 accent-[rgb(var(--accent))]" /><span>{t('onb.dual')}{dual && !setup.shared && <span className="block text-[12px] text-muted">{t('onb.dual.hint')}</span>}</span></label>
          </div>
        )}
        <Button className="mt-8 w-full" onClick={() => void start()}>{t('onb.start')}</Button>
      </motion.div>
    </motion.div>
  )
}
