import { FolderOpen } from 'lucide-react'
import { useEffect, useState } from 'react'
import clsx from 'clsx'
import { LOADERS, LOADER_INFO, recommendRamMb, type Loader } from '@trm/core'
import { CheckBox } from './Check'
import { Button, Dialog } from './ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useT } from '../lib/i18n'
import { useStore } from '../lib/store'
import { num } from '../lib/format'

const field = 'field !h-10 w-full'

export function ImportDialog({ onClose }: { onClose: () => void }) {
  const t = useT()
  const notify = useStore((s) => s.notify)
  const openServer = useStore((s) => s.openServer)
  const [path, setPath] = useState('')
  const [name, setName] = useState('')
  const [loader, setLoader] = useState<Loader>('paper')
  const [version, setVersion] = useState('')
  const [versions, setVersions] = useState<string[]>([])
  const [ram, setRam] = useState(4096)
  const [eula, setEula] = useState(false)
  const [busy, setBusy] = useState(false)
  const proxy = LOADER_INFO[loader].proxy

  useEffect(() => { invoke('system.memory').then((m) => setRam(recommendRamMb(m.totalMb))).catch(() => {}) }, [])
  useEffect(() => { setVersions([]); invoke('versions.list', loader).then((v) => setVersions(v.map((x) => x.id))).catch(() => {}) }, [loader])

  const go = async () => {
    setBusy(true)
    const r = await act(() => invoke('servers.import', { path, name: name.trim(), loader, mcVersion: version.trim(), ramMb: ram, acceptEula: true }))
    setBusy(false)
    if (r) { notify(t('im.done')); onClose(); openServer(r.id) }
  }
  const valid = !!path && !!name.trim() && !!version.trim() && (proxy || eula)

  return (
    <Dialog label={t('im.title')} onClose={onClose} locked={busy} width={520}>
      <div className="overflow-y-auto p-7">
        <h2 className="mb-1.5 pr-10 text-[21px] font-bold tracking-[-0.02em]">{t('im.title')}</h2>
        <p className="mb-4 text-[12.5px] text-muted">{t('im.hint')}</p>
        <div className="space-y-3">
          <button onClick={async () => { const p = await act(() => invoke('dialog.folder')); if (p) { setPath(p); setName((n) => n || p.split(/[\\/]/).filter(Boolean).pop() || '') } }} className="press no-drag flex w-full items-center gap-3 rounded-[14px] bg-line/[0.06] p-3.5 text-left hover:bg-line/[0.1]">
            <FolderOpen size={18} strokeWidth={1.5} className="text-accent" /><span className="min-w-0 flex-1 truncate text-[13px]">{path || t('im.pick')}</span>
          </button>
          <label className="block"><span className="mb-1.5 block text-[12.5px] text-muted">{t('wiz.name')}</span><input value={name} maxLength={40} onChange={(e) => setName(e.target.value)} className={field} /></label>
          <div className="grid gap-3 sm:grid-cols-2">
            <label className="block"><span className="mb-1.5 block text-[12.5px] text-muted">{t('im.loader')}</span>
              <select value={loader} onChange={(e) => setLoader(e.target.value as Loader)} className={field}>{LOADERS.filter((l) => LOADER_INFO[l].edition === 'java').map((l) => <option key={l} value={l}>{LOADER_INFO[l].label}</option>)}</select></label>
            <label className="block"><span className="mb-1.5 block text-[12.5px] text-muted">{t('im.version')}</span>
              <input list="imp-versions" value={version} onChange={(e) => setVersion(e.target.value)} className={clsx(field, 'font-mono')} /><datalist id="imp-versions">{versions.slice(0, 60).map((v) => <option key={v} value={v} />)}</datalist></label>
          </div>
          <label className="block"><span className="mb-1.5 block text-[12.5px] text-muted">{t('wiz.ram')}: <span className="font-mono text-fg">{num(ram / 1024, 1)} GB</span></span><input type="range" min={1024} max={32768} step={512} value={ram} onChange={(e) => setRam(Number(e.target.value))} className="no-drag w-full" /></label>
          {!proxy && (
            <CheckBox checked={eula} onChange={setEula}>{t('wiz.eula')} <button type="button" onClick={() => invoke('shell.openExternal', 'https://aka.ms/MinecraftEULA')} className="no-drag text-accent underline underline-offset-2">{t('wiz.eula.link')}</button>
            </CheckBox>
          )}
        </div>
        <div className="mt-6 flex justify-end"><Button disabled={!valid || busy} onClick={go}>{busy ? '…' : t('im.go')}</Button></div>
      </div>
    </Dialog>
  )
}
