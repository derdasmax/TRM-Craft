import { Check, FileArchive, Search } from 'lucide-react'
import { useEffect, useState } from 'react'
import clsx from 'clsx'
import { recommendRamMb, type ModHit, type ModpackSource } from '@trm/core'
import { CheckBox } from './Check'
import { Button, Dialog } from './ui'
import { Bar } from './UpdateDialog'
import { act } from '../lib/act'
import { invoke, fileInput } from '../lib/bridge'
import { useT } from '../lib/i18n'
import { useStore } from '../lib/store'
import { num } from '../lib/format'

const field = 'field !h-10 w-full'

export function ModpackDialog({ onClose }: { onClose: () => void }) {
  const t = useT()
  const openServer = useStore((s) => s.openServer)
  const notify = useStore((s) => s.notify)
  const [query, setQuery] = useState('')
  const [hits, setHits] = useState<ModHit[]>([])
  const [source, setSource] = useState<ModpackSource | null>(null)
  const [label, setLabel] = useState('')
  const [name, setName] = useState('')
  const [ram, setRam] = useState(6144)
  const [eula, setEula] = useState(false)
  const [busy, setBusy] = useState(false)
  const [token] = useState(() => `pack-${Date.now()}`)
  const p = useStore((s) => s.progress[token])

  useEffect(() => { invoke('system.memory').then((m) => setRam(Math.max(4096, recommendRamMb(m.totalMb)))).catch(() => {}) }, [])
  useEffect(() => {
    // Eine späte Antwort auf eine alte Suche darf die neue nie überschreiben.
    let old = false
    const h = setTimeout(() => { void act(() => invoke('mods.search', { source: 'modrinth', kind: 'modpack', query, offset: 0 })).then((r) => { if (!old) setHits(r?.hits ?? []) }) }, query ? 300 : 0)
    return () => { old = true; clearTimeout(h) }
  }, [query])

  const go = async () => {
    if (!source) return
    setBusy(true)
    const r = await act(() => invoke('modpacks.install', { token, source, name: name.trim(), ramMb: ram, acceptEula: true }))
    setBusy(false)
    if (r) { notify(r.warnings.length ? `${t('pack.done')} ${r.warnings.length} ${t('mods.warnings')}` : t('pack.done')); onClose(); openServer(r.record.id) }
  }

  return (
    <Dialog label={t('pack.title')} onClose={onClose} locked={busy} width={580}>
      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto p-7">
        <h2 className="mb-4 pr-10 text-[21px] font-bold tracking-[-0.02em]">{t('pack.title')}</h2>
        <label className="field relative mb-3 flex !h-10 shrink-0 items-center !rounded-full !px-0">
          <Search size={14} className="absolute left-4 text-muted" strokeWidth={1.75} />
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t('pack.search')} aria-label={t('pack.search')} className="field-bare h-full w-full bg-transparent pl-10 pr-3 text-[13.5px] outline-none" />
        </label>
        <ul className="-mx-2 mb-3 max-h-[300px] min-h-[150px] flex-1 overflow-y-auto">
          {hits.map((h) => (
            <li key={h.id}>
              <button onClick={() => { setSource({ type: 'modrinth', projectId: h.id }); setLabel(h.title); setName((n) => n || h.title) }} aria-pressed={source?.type === 'modrinth' && source.projectId === h.id} className={clsx('no-drag flex w-full items-center gap-3 rounded-[13px] px-2.5 py-2 text-left hover:bg-line/[0.05]', source?.type === 'modrinth' && source.projectId === h.id && '!bg-accent/[0.13]')}>
                {h.iconUrl ? <img src={h.iconUrl} alt="" className="h-9 w-9 rounded-[10px] object-cover" /> : <div className="h-9 w-9 rounded-[10px] bg-raised" />}
                <div className="min-w-0 flex-1"><div className="truncate text-[13.5px] font-medium">{h.title}</div><div className="line-clamp-1 text-[12px] text-muted">{h.description}</div></div>
                {source?.type === 'modrinth' && source.projectId === h.id && <Check size={16} className="text-accent" />}
              </button>
            </li>
          ))}
        </ul>
        <label className="press mb-4 flex shrink-0 cursor-pointer items-center gap-3 rounded-[14px] bg-line/[0.06] p-3.5 hover:bg-line/[0.1]">
          <FileArchive size={18} strokeWidth={1.5} className="text-accent" />
          <span className="min-w-0 flex-1 truncate text-[13px]">{source?.type === 'file' ? source.path : t('pack.file')}</span>
          <input {...fileInput(['mrpack', 'zip'], (path, file) => { setSource({ type: 'file', path }); setLabel(file); setName((n) => n || file.replace(/\.(mrpack|zip)$/i, '')) })} className="sr-only" />
        </label>
        {source && (
          <div className="space-y-3">
            <div className="text-[12.5px] text-muted">{t('pack.chosen')}: <span className="text-fg">{label}</span></div>
            <label className="block"><span className="mb-1.5 block text-[12.5px] text-muted">{t('pack.name')}</span><input value={name} maxLength={40} onChange={(e) => setName(e.target.value)} className={field} /></label>
            <label className="block"><span className="mb-1.5 block text-[12.5px] text-muted">{t('pack.ram')}: <span className="font-mono text-fg">{num(ram / 1024, 1)} GB</span></span><input type="range" min={2048} max={32768} step={512} value={ram} onChange={(e) => setRam(Number(e.target.value))} className="no-drag w-full" /></label>
            <CheckBox checked={eula} onChange={setEula}>{t('pack.eula')} <button type="button" onClick={() => invoke('shell.openExternal', 'https://aka.ms/MinecraftEULA')} className="no-drag text-accent underline underline-offset-2">EULA</button>
            </CheckBox>
            {busy && <div role="status" className="space-y-2 text-[13px] text-muted"><Bar value={p?.percent ?? null} label={t('pack.install')} />{p?.label ?? '…'}{p?.percent != null ? ` ${p.percent} %` : ''}</div>}
            <div className="flex justify-end"><Button disabled={!eula || !name.trim() || busy} onClick={go}>{t('pack.install')}</Button></div>
          </div>
        )}
      </div>
    </Dialog>
  )
}
