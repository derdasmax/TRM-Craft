import { AppWindow, Copy, LayoutPanelTop, Play, RefreshCw, Settings, Square, X, type LucideIcon } from 'lucide-react'
import { copyText } from '../lib/clipboard'
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import clsx from 'clsx'
import { invoke } from '../lib/bridge'
import { useStore } from '../lib/store'
import { PopupRoot } from './PopupRoot'

export const prettyShortcut = (acc: string) => acc.replace(/CommandOrControl|CmdOrCtrl|Control|Ctrl/gi, 'Strg').replace(/\+/g, '+').replace(/Alt/g, 'Alt').replace(/Shift/g, 'Umschalt')

function Item({ lead, icon: I, label, hint, onClick, disabled, dot, right, danger, id }: { lead?: ReactNode; icon?: LucideIcon; label: string; hint?: string; onClick: () => void; disabled?: boolean; dot?: boolean; right?: ReactNode; danger?: boolean; id: string }) {
  return (
    <button role="menuitem" data-item={id} disabled={disabled} onClick={onClick} title={hint}
      className={clsx('menu-item group flex h-9 w-full items-center gap-3 rounded-[6px] px-2.5 text-left text-[13px] outline-none disabled:opacity-40', danger && 'text-danger')}>
      <span className="grid h-4 w-4 shrink-0 place-items-center">{lead ?? (I ? <I size={16} strokeWidth={1.6} /> : null)}</span>
      <span className="min-w-0 flex-1 truncate">{label}</span>
      {dot && <span className="h-2 w-2 shrink-0 rounded-full bg-accent" aria-label="Neu" />}
      {right ?? (hint && <span className="shrink-0 text-[11.5px] text-muted">{hint}</span>)}
    </button>
  )
}
const Sep = () => <div role="separator" className="mx-1 my-1 h-px bg-line/[0.09]" />

/** Eigenes Tray-Menü im Windows-11-Stil. Pfeiltasten, Enter und Esc funktionieren; Klick daneben schließt es (Fokusverlust im Hauptprozess). */
export function TrayMenuView() {
  const serverMap = useStore((s) => s.servers)
  const servers = useMemo(() => Object.values(serverMap), [serverMap])
  const shortcut = useStore((s) => s.settings.tray.shortcut)
  const phase = useStore((s) => s.updater?.phase)
  const root = useRef<HTMLDivElement>(null)
  const [msg, setMsg] = useState('')
  const running = servers.filter((s) => s.status === 'running' || s.status === 'starting')
  const hasUpdate = phase === 'available' || phase === 'downloading' || phase === 'ready'
  const act = useCallback((a: Parameters<typeof invoke<'tray.action'>>[1] extends infer T ? T : never) => void invoke('tray.action', a as never).catch(() => {}), [])
  const close = () => void invoke('popup.close')

  const focusFirst = useCallback(() => { setMsg(''); requestAnimationFrame(() => root.current?.querySelector<HTMLElement>('[role=menuitem]:not(:disabled)')?.focus()) }, [])
  useEffect(() => { focusFirst() }, [focusFirst])

  const target = useMemo(() => [...running].sort((a, b) => b.players.length - a.players.length)[0] ?? servers[0], [running, servers])
  const copyJoin = async () => {
    if (!target) { setMsg('Noch kein Server'); return }
    try {
      const j = await invoke('net.join', target.id)
      const addr = j.java?.address ?? (j.bedrock ? `${j.bedrock.address}:${j.bedrock.port}` : '')
      if (!addr) throw new Error('keine Adresse')
      await copyText(addr); setMsg(`Kopiert: ${addr}`)
      setTimeout(close, 700)
    } catch { setMsg('Keine Join-Adresse verfügbar') }
  }
  const toggle = (id: string, on: boolean) => { void invoke(on ? 'servers.stop' : 'servers.start', id).catch(() => {}) }
  const onKey = (e: React.KeyboardEvent) => {
    const items = [...(root.current?.querySelectorAll<HTMLElement>('[role=menuitem]:not(:disabled)') ?? [])]
    if (!items.length) return
    const i = items.indexOf(document.activeElement as HTMLElement)
    if (e.key === 'ArrowDown') { e.preventDefault(); items[(i + 1) % items.length]!.focus() }
    else if (e.key === 'ArrowUp') { e.preventDefault(); items[(i - 1 + items.length) % items.length]!.focus() }
    else if (e.key === 'Home') { e.preventDefault(); items[0]!.focus() }
    else if (e.key === 'End') { e.preventDefault(); items[items.length - 1]!.focus() }
    else if (e.key === 'Tab') { e.preventDefault(); items[(i + (e.shiftKey ? -1 : 1) + items.length) % items.length]!.focus() }
  }
  return (
    <PopupRoot onShown={focusFirst}>
      <div ref={root} role="menu" aria-label="TRM-Craft" data-tray-menu onKeyDown={onKey} className="p-1.5">
        <Item id="flyout" icon={LayoutPanelTop} label="Schnellansicht öffnen" hint={prettyShortcut(shortcut)} onClick={() => act({ action: 'open-flyout' })} />
        <Item id="app" icon={AppWindow} label="TRM-Craft öffnen" onClick={() => act({ action: 'open-app' })} />
        <Sep />
        {servers.length === 0 && <div className="px-2.5 py-2 text-[12.5px] text-muted">Noch kein Server angelegt</div>}
        {servers.map((s) => {
          const on = s.status === 'running' || s.status === 'starting'
          return (
            <div key={s.id} data-server-row={s.id} data-running={on ? '1' : '0'}>
              <Item id={`server-${s.id}`} label={s.name} lead={<span className={clsx('h-2 w-2 rounded-full', on ? 'bg-accent' : 'bg-muted/60')} />}
                hint={on ? `${s.name} stoppen` : `${s.name} starten`} onClick={() => toggle(s.id, on)}
                right={<span className="flex shrink-0 items-center gap-2 text-[11.5px] text-muted">
                  {on && <span>{s.players.length} Spieler</span>}
                  <span className="grid h-6 w-6 place-items-center rounded-[5px] bg-fg/[0.06]">{on ? <Square size={11} strokeWidth={2} /> : <Play size={11} strokeWidth={2} />}</span>
                </span>} />
            </div>
          )
        })}
        <Item id="stop-all" icon={Square} label="Alle Server stoppen" disabled={running.length === 0} onClick={() => act({ action: 'stop-all' })} />
        <Sep />
        <Item id="copy-join" icon={Copy} label="Join-Adresse kopieren" disabled={servers.length === 0} onClick={() => void copyJoin()} />
        <Item id="updates" icon={RefreshCw} label="Nach Updates suchen" dot={hasUpdate} onClick={() => act({ action: 'check-updates' })} />
        <Item id="settings" icon={Settings} label="Einstellungen" onClick={() => act({ action: 'settings' })} />
        <Sep />
        <Item id="quit" icon={X} label="TRM-Craft beenden" danger onClick={() => act({ action: 'quit' })} />
        <div role="status" aria-live="polite" className={clsx('px-2.5 text-[11.5px] text-muted', msg ? 'pb-1.5 pt-1' : 'h-0 overflow-hidden')} data-menu-msg>{msg}</div>
      </div>
    </PopupRoot>
  )
}
