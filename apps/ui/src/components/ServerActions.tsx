import { Play, RotateCw, Skull, Square } from 'lucide-react'
import type { ServerView } from '@trm/core'
import { Button, IconButton } from './ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useT } from '../lib/i18n'

/** `compact`: eine beschriftete Hauptaktion, Stoppen nur als Symbol (Zeilen im Dashboard). */
export function ServerActions({ s, compact }: { s: ServerView; compact?: boolean }) {
  const t = useT()
  const idle = s.status === 'stopped' || s.status === 'crashed'
  const up = s.status === 'running'
  return (
    <div className="flex items-center gap-2" onClick={(e) => e.stopPropagation()}>
      {idle && <Button aria-label={t('srv.start')} size={compact ? 'sm' : 'md'} className={compact ? '!h-8 !px-4' : undefined} onClick={() => act(() => invoke('servers.start', s.id))}><Play size={13} strokeWidth={0} fill="currentColor" />{t('srv.start')}</Button>}
      {up && <Button variant="ghost" aria-label={t('srv.restart')} size={compact ? 'sm' : 'md'} className={compact ? '!h-8 !px-3.5' : undefined} onClick={() => act(() => invoke('servers.restart', s.id))}><RotateCw size={14} strokeWidth={2} />{t('srv.restart')}</Button>}
      {up && (compact
        ? <IconButton label={t('srv.stop')} icon={Square} tone="danger" onClick={() => act(() => invoke('servers.stop', s.id))} />
        : <Button variant="danger" aria-label={t('srv.stop')} onClick={() => act(() => invoke('servers.stop', s.id))}><Square size={12} strokeWidth={0} fill="currentColor" />{t('srv.stop')}</Button>)}
      {(s.status === 'starting' || s.status === 'stopping') && <Button variant="ghost" size={compact ? 'sm' : 'md'} aria-label={t('srv.kill')} onClick={() => act(() => invoke('servers.kill', s.id))}><Skull size={14} strokeWidth={2} />{t('srv.kill')}</Button>}
    </div>
  )
}
