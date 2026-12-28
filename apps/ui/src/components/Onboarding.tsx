import { accents } from '../lib/accents'
import { Button, Dialog, Segmented } from './ui'
import { CheckBox } from './Check'
import { Logo } from './Logo'
import { useStore } from '../lib/store'
import { useT, type Key } from '../lib/i18n'
import clsx from 'clsx'
import { useEffect, useState } from 'react'
import type { SetupOs, SetupState } from '@trm/core'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'

export function Onboarding() {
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
    <Dialog label={t('onb.title')} onClose={() => {}} locked width={540} data-onboarding="">
      <div className="overflow-y-auto p-8">
        <Logo size={52} id="onb" />
        <h2 className="mt-5 text-[28px] font-bold leading-tight tracking-[-0.025em]">{t('onb.title')}</h2>
        <p className="mt-2 text-[13.5px] leading-relaxed text-muted">{t('onb.body')}</p>
        <p className="mt-2 text-[12.5px] text-muted" data-onb-next>{t('onb.next')}</p>
        <div className="mt-6 flex flex-col gap-4">
          <Segmented id="onb-lang" value={s.language} onChange={(language) => update({ language })} options={[{ value: 'de', label: 'Deutsch' }, { value: 'en', label: 'English' }]} />
          <div className="no-drag flex gap-2">
            {accents.map((a) => (
              <button key={a} data-accent={a} aria-label={t(`accent.${a}` as Key)} aria-pressed={s.accent === a} onClick={() => update({ accent: a })} className={clsx('h-7 w-7 rounded-full bg-accent transition-transform duration-150 active:scale-90', s.accent === a && 'ring-2 ring-fg ring-offset-2 ring-offset-[rgb(var(--surface))]')} />
            ))}
          </div>
        </div>
        {setup && (
          <div className="mt-6">
            <div className="mb-2 text-[13px] font-medium" id="onb-os">{t('onb.os')}</div>
            <div role="radiogroup" aria-labelledby="onb-os" className="grid grid-cols-2 gap-3">
              {(['windows', 'linux'] as const).map((x) => (
                <button key={x} role="radio" aria-checked={os === x} data-os={x} onClick={() => { setOs(x); setWrong(null) }} className={clsx('press no-drag rounded-tile border p-4 text-left', os === x ? 'border-accent bg-accent/[0.12]' : 'border-line/10 bg-line/[0.04] hover:bg-line/[0.08]')}>
                  <span className="block text-[15px] font-semibold">{x === 'windows' ? 'Windows' : 'Linux – WildOS'}</span>
                  <span className="mt-0.5 block text-[12px] text-muted">{t(x === 'windows' ? 'onb.os.windows' : 'onb.os.linux')}</span>
                  {setup.os === x && <span className="mt-2 block text-[11.5px] text-accent">{t('onb.os.detected')}{setup.distro ? `: ${setup.distro.pretty_name}` : ''}</span>}
                </button>
              ))}
            </div>
            {wrong && <div role="alert" data-os-mismatch className="mt-3 rounded-card bg-warn/10 p-3 text-[13px] leading-relaxed">{wrong}<div className="mt-2"><Button variant="ghost" onClick={() => void invoke('shell.openExternal', 'https://github.com/derdasmax/TRM-Craft/releases/latest')}>{t('onb.download')}</Button></div></div>}
            <CheckBox className="mt-4" checked={dual} onChange={setDual} data-dual-check="">{t('onb.dual')}{dual && !setup.shared && <span className="block text-[12px] text-muted">{t('onb.dual.hint')}</span>}</CheckBox>
          </div>
        )}
        <Button size="lg" data-autofocus className="mt-8 w-full" onClick={() => void start()}>{t('onb.start')}</Button>
      </div>
    </Dialog>
  )
}
