import { Play, RotateCw, Square, Skull } from 'lucide-react'
import type { ServerView } from '@trm/core'
import { Button } from './ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useT } from '../lib/i18n'

const danger = '!border-[#47232A] !bg-[#2A1416] !text-[#F2A7AE] hover:!bg-[#341a1d]'

/** `wide`: Knöpfe füllen die Breite (Serverkarte im Dashboard). */
export function ServerActions({ s, compact, wide }: { s: ServerView; compact?: boolean; wide?: boolean }) {
  const t = useT()
  const idle = s.status === 'stopped' || s.status === 'crashed'
  const up = s.status === 'running'
  const label = (k: string) => (compact && !wide ? undefined : k)
  return (
    <div className={wide ? 'grid grid-flow-col auto-cols-fr gap-2' : 'flex items-center gap-2'} onClick={(e) => e.stopPropagation()}>
      {idle && <Button aria-label={t('srv.start')} onClick={() => act(() => invoke('servers.start', s.id))}><Play size={14} strokeWidth={2} />{label(t('srv.start'))}</Button>}
      {up && <Button variant="ghost" aria-label={t('srv.restart')} onClick={() => act(() => invoke('servers.restart', s.id))}><RotateCw size={14} strokeWidth={2} />{label(t('srv.restart'))}</Button>}
      {up && <Button variant="ghost" className={danger} aria-label={t('srv.stop')} onClick={() => act(() => invoke('servers.stop', s.id))}><Square size={14} strokeWidth={2} />{label(t('srv.stop'))}</Button>}
      {(s.status === 'starting' || s.status === 'stopping') && <Button variant="ghost" aria-label={t('srv.kill')} onClick={() => act(() => invoke('servers.kill', s.id))}><Skull size={14} strokeWidth={2} />{label(t('srv.kill'))}</Button>}
    </div>
  )
}
