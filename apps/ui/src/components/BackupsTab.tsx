import { Archive, FolderOpen } from 'lucide-react'
import { useState } from 'react'
import type { BackupInfo, ServerView } from '@trm/core'
import { Button, NumberField } from './ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useT } from '../lib/i18n'
import { OffsiteCard } from './OffsiteSection'
import { TimeMachine } from './TimeMachine'
import { LoadState } from './LoadState'
import { useLoad } from '../lib/load'
import { useStore } from '../lib/store'

export function BackupsTab({ server }: { server: ServerView }) {
  const t = useT()
  const notify = useStore((s) => s.notify)
  const [busy, setBusy] = useState(false)
  const q = useLoad(() => invoke('backups.list', server.id), [server.id], 'Sicherungen laden')
  const list: BackupInfo[] = q.data ?? []
  const load = () => q.reload()
  const patch = (backup: ServerView['backup']) => act(() => invoke('servers.update', { id: server.id, patch: { backup } }))

  return (
    <div className="space-y-6">
      <section className="card grid gap-4  p-5 c-sm:grid-cols-2">
        <div><span className="mb-1.5 block text-[12.5px] text-muted">{t('bk.keep')}</span>
          <NumberField min={1} max={200} value={server.backup.keep} onCommit={(keep) => void patch({ ...server.backup, keep })} label={t('bk.keep')} className="w-28" /></div>
        <div><span className="mb-1.5 block text-[12.5px] text-muted">{t('bk.dir')}</span>
          <div className="flex items-center gap-2">
            <span className="min-w-0 flex-1 truncate font-mono text-[12px]">{server.backup.dir ?? t('bk.dir.default')}</span>
            <Button variant="ghost" onClick={async () => { const d = await act(() => invoke('dialog.folder')); if (d) { await patch({ ...server.backup, dir: d }); void load() } }}><FolderOpen size={14} />{t('bk.dir.pick')}</Button>
            {server.backup.dir && <Button variant="ghost" onClick={async () => { await patch({ keep: server.backup.keep }); void load() }}>{t('bk.dir.reset')}</Button>}
          </div></div>
      </section>

      <section>
        <div className="mb-3 flex justify-end">
          <Button disabled={busy} onClick={async () => { setBusy(true); const r = await act(() => invoke('backups.create', { id: server.id })); setBusy(false); if (r) { notify(t('bk.done')); void load() } }}><Archive size={14} />{busy ? t('bk.running') : t('bk.create')}</Button>
        </div>
        {q.status !== 'ready' ? <LoadState q={q} /> : list.length === 0 ? <div className="empty px-6 py-10 text-center text-[13px] text-muted">{t('bk.empty')}</div> : (
          <TimeMachine server={server} list={list} onChanged={() => void load()} />
        )}
      </section>
      <OffsiteCard serverId={server.id} />
    </div>
  )
}
