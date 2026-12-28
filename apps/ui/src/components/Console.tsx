import clsx from 'clsx'
import { ArrowDown, Download, Search } from 'lucide-react'
import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type RefObject } from 'react'
import type { ServerView } from '@trm/core'
import { Button, IconButton, Segmented } from './ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { groupLines, stepHistory } from '../lib/consoleView'
import { useT } from '../lib/i18n'
import { lineLevel, parseColored, type Level } from '../lib/mccolors'
import { useRenderCount } from '../lib/renderDebug'
import { loadLogs, useStore } from '../lib/store'

const COMMANDS = ['advancement', 'ban', 'ban-ip', 'banlist', 'clear', 'difficulty', 'effect', 'enchant', 'execute', 'experience', 'fill', 'gamemode', 'gamerule', 'give', 'help', 'kick', 'kill', 'list', 'locate', 'msg', 'op', 'pardon', 'publish', 'reload', 'save-all', 'say', 'seed', 'setblock', 'spawnpoint', 'stop', 'summon', 'tag', 'teleport', 'tellraw', 'time', 'title', 'tp', 'weather', 'whitelist', 'worldborder']
const EMPTY: string[] = []
const LEVEL: Record<Level, string> = { info: '', warn: 'text-warn', error: 'text-danger' }
const HEAD = /^\[?(?:\d{4}-\d\d-\d\d )?(\d{1,2}:\d{2}:\d{2})(?::\d+)?\]?\s*(?:(?:\[[^\]]*\/)?(INFO|WARN|ERROR|FATAL|DEBUG)\]:?)?\s*/

const Line = memo(function Line({ text }: { text: string }) {
  const level = lineLevel(text)
  // Uhrzeit und Stufe treten zurück, die Meldung selbst steht vorn.
  const plain = !/\x1b|§/.test(text)  
  const m = plain ? HEAD.exec(text) : null
  return (
    <div className="whitespace-pre-wrap break-words">
      {m ? <><span className="text-quiet">{m[1]} </span>{m[2] && <span className={clsx('font-semibold', level === 'info' ? 'text-accent' : LEVEL[level])}>{m[2]} </span>}<span className={level === 'info' ? 'text-dim' : LEVEL[level]}>{text.slice(m[0].length)}</span></>
        : parseColored(text).map((s, i) => <span key={i} className={LEVEL[level]} style={{ color: level === 'info' ? s.color : undefined, fontWeight: s.bold ? 700 : undefined, fontStyle: s.italic ? 'italic' : undefined, textDecoration: s.underline ? 'underline' : undefined }}>{s.text}</span>)}
    </div>
  )
})

/** Ein Stück der Konsole. Weit außerhalb des sichtbaren Bereichs bleibt nur ein Platzhalter mit gleicher Höhe stehen. */
const Chunk = memo(function Chunk({ lines, root, eager }: { lines: string[]; root: RefObject<HTMLDivElement | null>; eager: boolean }) {
  const el = useRef<HTMLDivElement>(null)
  const [near, setNear] = useState(eager)
  const height = useRef(0)
  useEffect(() => {
    const n = el.current
    if (!n || typeof IntersectionObserver === 'undefined') { setNear(true); return }
    const io = new IntersectionObserver(([e]) => { if (!e) return; if (!e.isIntersecting && e.boundingClientRect.height) height.current = n.offsetHeight; setNear(e.isIntersecting) }, { root: root.current, rootMargin: '900px 0px' })
    io.observe(n)
    return () => io.disconnect()
  }, [root])
  return <div ref={el} style={near ? undefined : { height: height.current || lines.length * 20 }}>{near && lines.map((l, i) => <Line key={i} text={l} />)}</div>
}, (a, b) => a.root === b.root && a.lines.length === b.lines.length && a.lines[0] === b.lines[0] && a.lines.every((l, i) => l === b.lines[i]))

/** Befehlszeile mit Verlauf (Pfeil hoch/runter) und Vervollständigung (Tab). */
function CommandLine({ id, online }: { id: string; online: boolean }) {
  const t = useT()
  const [input, setInput] = useState('')
  const [history, setHistory] = useState<string[]>([])
  const [at, setAt] = useState(-1)
  const suggestion = useMemo(() => {
    const w = input.trimStart()
    if (!w || w.includes(' ')) return null
    return COMMANDS.find((c) => c.startsWith(w.toLowerCase()) && c !== w.toLowerCase()) ?? null
  }, [input])
  const send = () => {
    const cmd = input.trim().replace(/^\//, '')
    if (!cmd) return
    setInput(''); setAt(-1)
    setHistory((h) => [cmd, ...h.filter((x) => x !== cmd)].slice(0, 100))
    void act(() => invoke('servers.command', { id, command: cmd }))
  }
  return (
    <form onSubmit={(e) => { e.preventDefault(); send() }} className="flex items-center gap-2 border-t border-line/[0.07] py-2 pl-4 pr-2">
      <span className="font-mono text-[14px] font-bold text-accent" aria-hidden>&gt;</span>
      <div className="relative flex-1">
        {suggestion && <div aria-hidden className="pointer-events-none absolute inset-0 flex items-center font-mono text-[13px] text-quiet"><span className="invisible">{input.trimStart()}</span>{suggestion.slice(input.trimStart().length)}</div>}
        <input
          value={input}
          onChange={(e) => setInput(e.target.value)}
          disabled={!online}
          placeholder={online ? t('con.placeholder') : t('con.offline')}
          aria-label={t('con.placeholder')}
          data-command
          onKeyDown={(e) => {
            if (e.key === 'Tab' && suggestion) { e.preventDefault(); setInput(`${suggestion} `) }
            else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') { e.preventDefault(); const n = stepHistory(at, e.key === 'ArrowUp' ? 1 : -1, history.length); setAt(n); setInput(n < 0 ? '' : history[n]!) }
          }}
          className="field-bare no-drag h-9 w-full select-text bg-transparent font-mono text-[13px] outline-none disabled:opacity-60"
          autoComplete="off"
          spellCheck={false}
        />
      </div>
      <Button type="submit" variant="ghost" size="sm" className="!h-8 !px-3.5" disabled={!online || !input.trim()}>{t('con.send')}</Button>
    </form>
  )
}

/** Live-Konsole mit Filter und Befehlszeile. `full` (eigener Reiter): zusätzlich Suche und Export. */
export function Console({ server, full = false }: { server: ServerView; full?: boolean }) {
  useRenderCount('Console')
  const t = useT()
  const lines = useStore((s) => s.logs[server.id]) ?? EMPTY
  const base = useStore((s) => s.logBase[server.id]) ?? 0
  const visible = useStore((s) => s.visible)
  const [query, setQuery] = useState('')
  const [filter, setFilter] = useState<'all' | Level>('all')
  const [stuck, setStuck] = useState(true)
  const box = useRef<HTMLDivElement>(null)
  const inner = useRef<HTMLDivElement>(null)
  const stick = useRef(true)
  const online = server.status === 'running' || server.status === 'starting'

  useEffect(() => { void loadLogs(server.id) }, [server.id])
  const groups = useMemo(() => groupLines(lines, base, filter, query), [lines, base, filter, query])
  const toEnd = () => { const el = box.current; if (el) el.scrollTop = el.scrollHeight }
  useLayoutEffect(() => { if (stick.current) toEnd() }, [groups, visible])
  // Umbrüche ändern die Höhe (Fenstergröße, Platzhalter): Wer unten steht, bleibt unten.
  useEffect(() => {
    if (!inner.current || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(() => { if (stick.current) toEnd() })
    ro.observe(inner.current)
    if (box.current) ro.observe(box.current)
    return () => ro.disconnect()
  }, [])

  const exportLog = () => {
     
    const text = lines.map((l) => l.replace(/\x1b\[[\d;]*m|§[0-9a-fk-or]/gi, '')).join('\n')
    const a = document.createElement('a')
    a.href = URL.createObjectURL(new Blob([text], { type: 'text/plain' }))
    a.download = `${server.name}-log.txt`
    a.click()
    setTimeout(() => URL.revokeObjectURL(a.href), 10_000)
  }

  return (
    <section className={clsx('card flex min-w-0 flex-col overflow-hidden !bg-[var(--well)]', full ? 'relative h-[max(360px,calc(var(--vh,100vh)-234px))]' : 'h-full min-h-[420px] c-lg:absolute c-lg:inset-0')} data-console>
      <header className="flex flex-wrap items-center gap-2 py-3 pl-5 pr-3">
        <h2 className="mr-auto text-[14px] font-semibold">{t('con.title')}</h2>
        {full && <label className="field relative flex min-w-[150px] flex-1 items-center !rounded-full !px-0 c-md:max-w-[240px]"><Search size={14} className="absolute left-3 text-muted" strokeWidth={1.9} /><input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t('con.search')} aria-label={t('con.search')} className="field-bare h-full w-full bg-transparent pl-9 pr-3 text-[13px] outline-none" /></label>}
        <Segmented id={`con-${server.id}`} label={t('con.filter')} value={filter} onChange={setFilter} options={[{ value: 'all', label: t('con.all') }, { value: 'warn', label: t('con.warn') }, { value: 'error', label: t('con.error') }]} />
        {full && <IconButton label={t('con.export')} icon={Download} disabled={!lines.length} onClick={exportLog} />}
      </header>
      <div ref={box} onScroll={(e) => { const el = e.currentTarget; const s = el.scrollHeight - el.scrollTop - el.clientHeight < 40; stick.current = s; if (s !== stuck) setStuck(s) }} className="min-h-0 flex-1 select-text overflow-y-auto px-5 pb-3 font-mono text-[12.5px] leading-[1.6] [overflow-anchor:auto]" role="log" aria-live="off" tabIndex={0}>
        <div ref={inner}>
          {groups.length === 0 ? <p className="text-muted">{lines.length ? t('con.noMatch') : online ? t('con.wait') : t('con.empty')}</p> : groups.map((g, i) => <Chunk key={g.key} lines={g.lines} root={box} eager={i >= groups.length - 3} />)}
        </div>
      </div>
      {!stuck && <button onClick={() => { stick.current = true; setStuck(true); toEnd() }} className="press mat-pop absolute bottom-16 left-1/2 z-10 -ml-[60px] flex h-8 w-[120px] items-center justify-center gap-1.5 rounded-full text-[12px] font-semibold"><ArrowDown size={13} strokeWidth={2.2} />{t('con.toEnd')}</button>}
      <CommandLine key={server.id} id={server.id} online={online} />
    </section>
  )
}
