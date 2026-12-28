import clsx from 'clsx'
import { X, type LucideIcon } from 'lucide-react'
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ButtonHTMLAttributes, type ReactNode, type RefObject } from 'react'
import { createPortal } from 'react-dom'
import { usePresence } from '../lib/presence'
import { Spring } from '../lib/spring'
import { useT } from '../lib/i18n'
import { useEscape } from '../lib/useEscape'
import { rectScale, viewSize } from '../lib/zoom'

export function Button({ variant = 'primary', size = 'md', className, ...p }: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: 'primary' | 'ghost' | 'danger' | 'plain'; size?: 'sm' | 'md' | 'lg' }) {
  return (
    <button
      type="button"
      {...p}
      className={clsx(
        'press no-drag inline-flex shrink-0 items-center justify-center gap-2 whitespace-nowrap rounded-full font-semibold disabled:opacity-45',
        size === 'sm' ? 'h-7 px-3 text-[12px]' : size === 'lg' ? 'h-10 px-5 text-[14px]' : 'h-9 px-4 text-[13px]',
        variant === 'primary' && 'bg-accent text-accent-fg hover:bg-accent/90',
        variant === 'ghost' && 'bg-line/[0.09] text-fg hover:bg-line/[0.14]',
        variant === 'danger' && 'bg-[rgb(var(--danger-fill)/0.14)] text-danger hover:bg-[rgb(var(--danger-fill)/0.22)]',
        variant === 'plain' && 'text-dim hover:bg-line/[0.08] hover:text-fg',
        className,
      )}
    />
  )
}

/** Runder Knopf nur mit Symbol. `label` ist Pflicht: Er wird vorgelesen und als Hinweis gezeigt. */
export function IconButton({ label, icon: Icon, size = 32, tone, className, ...p }: ButtonHTMLAttributes<HTMLButtonElement> & { label: string; icon: LucideIcon; size?: number; tone?: 'danger' }) {
  return (
    <button type="button" aria-label={label} title={label} {...p} style={{ width: size, height: size, ...p.style }} className={clsx('press no-drag grid shrink-0 place-items-center rounded-full text-muted disabled:opacity-45', tone === 'danger' ? 'hover:bg-[rgb(var(--danger-fill)/0.14)] hover:text-danger' : 'hover:bg-line/10 hover:text-fg', className)}>
      <Icon size={Math.round(size * 0.5)} strokeWidth={1.9} />
    </button>
  )
}

export function Switch({ checked, onChange, label, disabled }: { checked: boolean; onChange: (v: boolean) => void; label: string; disabled?: boolean }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={clsx('group no-drag relative h-[26px] w-[44px] shrink-0 rounded-full disabled:opacity-45', checked ? 'bg-accent' : 'bg-line/[0.18]')}
    >
      <span className={clsx('absolute left-[2px] top-[2px] h-[22px] w-[22px] origin-center rounded-full bg-white shadow-[0_1px_3px_rgb(0_0_0/0.35)] transition-transform duration-300 ease-spring group-active:scale-x-110', checked && 'translate-x-[18px]')} />
    </button>
  )
}

/**
 * Hinterlegung des gewählten Eintrags. Sie liegt neben den Knöpfen (nicht in ihnen) und gleitet per Feder zum neuen Ziel,
 * auch wenn mitten in der Bewegung ein anderer Eintrag gewählt wird. Bei Größenänderungen springt sie mit.
 */
export function ActivePill({ host, active, className }: { host: RefObject<HTMLElement | null>; active: string; className?: string }) {
  const el = useRef<HTMLSpanElement>(null)
  const springs = useRef<Spring[] | null>(null)
  // Die Ref des Elternteils ist beim ersten Mal noch leer: Kinder kommen in React zuerst an die Reihe.
  const parent = useCallback(() => host.current ?? el.current?.parentElement ?? null, [host])
  useLayoutEffect(() => {
    const box = parent(), pill = el.current
    if (!box || !pill) return
    const cur = { x: 0, y: 0, w: 0, h: 0 }
    const paint = () => { pill.style.transform = `translate(${cur.x}px, ${cur.y}px)`; pill.style.width = `${cur.w}px`; pill.style.height = `${cur.h}px` }
    springs.current ??= (['x', 'y', 'w', 'h'] as const).map((k) => new Spring(0, (v) => { cur[k] = v; paint() }, { response: 0.32 }))
    const list = springs.current
    return () => list.forEach((s) => s.stop())
  }, [parent])
  const first = useRef(true)
  useLayoutEffect(() => {
    const box = parent(), pill = el.current
    if (!box || !pill || !springs.current) return
    const place = (jump: boolean) => {
      const t = box.querySelector<HTMLElement>('[aria-checked="true"], [aria-current="page"], [aria-selected="true"]')
      pill.style.opacity = t && t.offsetWidth ? '1' : '0'
      if (!t || !springs.current) return
      const goal = [t.offsetLeft, t.offsetTop, t.offsetWidth, t.offsetHeight]
      springs.current.forEach((s, i) => (jump ? s.jump(goal[i]!) : s.to(goal[i]!)))
    }
    place(first.current)
    first.current = false
    if (typeof ResizeObserver === 'undefined') return
    let started = false
    const ro = new ResizeObserver(() => { if (started) place(true); started = true })
    ro.observe(box)
    return () => ro.disconnect()
  }, [parent, active])
  return <span ref={el} aria-hidden className={clsx('pill', className)} />
}

export function Segmented<T extends string>({ value, options, onChange, id, label, className, children }: { value: T; options: { value: T; label: string; count?: number }[]; onChange: (v: T) => void; id: string; label?: string; className?: string; children?: ReactNode }) {
  const box = useRef<HTMLDivElement>(null)
  // Pfeiltasten wandern durch die Auswahl, wie es von Optionsfeldern bekannt ist.
  const key = (e: React.KeyboardEvent) => {
    const step = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 0
    if (!step) return
    e.preventDefault()
    const i = options.findIndex((o) => o.value === value)
    const next = options[(i + step + options.length) % options.length]
    if (!next) return
    onChange(next.value)
    box.current?.querySelector<HTMLElement>(`[data-seg="${next.value}"]`)?.focus()
  }
  return (
    <div ref={box} className={clsx('no-drag relative inline-flex shrink-0 rounded-full bg-line/[0.07] p-[3px]', className)} role="radiogroup" aria-label={label} data-segmented={id} onKeyDown={key}>
      <ActivePill host={box} active={value} className="rounded-full shadow-[inset_0_1px_0_rgb(255_255_255/0.08),0_1px_3px_rgb(0_0_0/0.18)] bg-[var(--pill)]" />
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          data-seg={o.value}
          aria-checked={value === o.value}
          tabIndex={value === o.value || !options.some((x) => x.value === value) ? 0 : -1}
          onClick={() => onChange(o.value)}
          className={clsx('relative h-[30px] whitespace-nowrap rounded-full px-3.5 text-[13px]', value === o.value ? 'font-semibold text-fg' : 'font-medium text-muted hover:text-fg')}
        >
          {o.label}{o.count ? <span className="ml-1.5 text-[11.5px] font-medium tabular-nums">{o.count}</span> : null}
        </button>
      ))}
      {children}
    </div>
  )
}

export function Row({ title, hint, children }: { title: string; hint?: string; children: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-6 py-3.5">
      <div className="min-w-0">
        <div className="text-[13.5px] font-medium">{title}</div>
        {hint && <div className="mt-0.5 text-[12.5px] leading-snug text-muted">{hint}</div>}
      </div>
      {children}
    </div>
  )
}

export function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="mb-6">
      <h2 className="mb-2 px-1 text-[13px] font-semibold text-dim">{title}</h2>
      <div className="card divide-y divide-line/[0.06] px-5 py-1">{children}</div>
    </section>
  )
}

/** Kopf einer Seite: großer Titel, darunter ein Satz, rechts die Aktionen. */
export function PageHead({ title, sub, children }: { title: ReactNode; sub?: ReactNode; children?: ReactNode }) {
  return (
    <header className="mb-6 flex flex-wrap items-end justify-between gap-x-6 gap-y-3">
      <div className="min-w-0">
        <h1 className="t-title text-balance">{title}</h1>
        {sub && <div className="mt-1.5 max-w-2xl text-[13.5px] leading-relaxed text-muted">{sub}</div>}
      </div>
      {children && <div className="flex flex-wrap items-center gap-2">{children}</div>}
    </header>
  )
}

/** Leerer Zustand mit einer klaren nächsten Handlung. */
export function Empty({ icon: Icon, title, children, action }: { icon: LucideIcon; title: string; children?: ReactNode; action?: ReactNode }) {
  return (
    <div className="empty grid place-items-center px-6 py-14 text-center">
      <div className="max-w-md">
        <Icon size={30} strokeWidth={1.5} className="mx-auto mb-4 text-accent" />
        <h2 className="t-head">{title}</h2>
        {children && <div className="mt-2 text-[13.5px] leading-relaxed text-muted">{children}</div>}
        {action && <div className="mt-5 flex flex-wrap justify-center gap-2">{action}</div>}
      </div>
    </div>
  )
}

export function Kpi({ label, children, sub, tone, onClick }: { label: ReactNode; children: ReactNode; sub?: ReactNode; tone?: 'accent' | 'warn' | 'danger'; onClick?: () => void }) {
  const C = onClick ? 'button' : 'div'
  return (
    <C onClick={onClick} className={clsx('card h-full w-full min-w-0 px-5 py-4 text-left', onClick && 'card-hit')} data-kpi>
      <div className="t-label truncate">{label}</div>
      <div className={clsx('mt-1 truncate text-[27px] font-bold leading-tight tracking-[-0.022em] tabular-nums', tone === 'accent' && 'text-accent', tone === 'warn' && 'text-warn', tone === 'danger' && 'text-danger')}>{children}</div>
      {sub && <div className="mt-0.5 truncate text-[12px] text-muted">{sub}</div>}
    </C>
  )
}

const FOCUSABLE = 'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])'

/**
 * Dialog über der ganzen App. Liegt immer direkt im Body, damit ihn keine Seite abschneidet. Hält den Fokus bei sich,
 * gibt ihn beim Schließen zurück und schließt mit Esc oder Klick daneben (außer `locked`).
 */
export function Dialog({ label, onClose, children, width = 560, locked = false, className, closeButton = true, ...rest }: { label: string; onClose: () => void; children: ReactNode; width?: number; locked?: boolean; className?: string; closeButton?: boolean } & Record<`data-${string}`, string | undefined>) {
  const t = useT()
  const panel = useRef<HTMLDivElement>(null)
  useEscape(() => { if (!locked) onClose() })
  // Vor dem ersten Bild: Wer nach Strg+K sofort tippt, verliert keinen Buchstaben.
  useLayoutEffect(() => {
    const before = document.activeElement as HTMLElement | null
    const p = panel.current
    if (p && !p.contains(document.activeElement)) (p.querySelector<HTMLElement>('[data-autofocus]') ?? p).focus({ preventScroll: true })
    return () => { if (before?.isConnected) before.focus({ preventScroll: true }) }
  }, [])
  const trap = (e: React.KeyboardEvent) => {
    if (e.key !== 'Tab' || !panel.current) return
    const list = [...panel.current.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((x) => x.offsetParent !== null)
    const [first, last] = [list[0], list.at(-1)]
    if (!first || !last) return
    if (e.shiftKey && (document.activeElement === first || document.activeElement === panel.current)) { e.preventDefault(); last.focus() }
    else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus() }
  }
  return createPortal(
    <div className="scrim fixed inset-0 z-50 grid place-items-center overflow-y-auto p-5" data-overlay onMouseDown={(e) => { if (e.target === e.currentTarget && !locked) onClose() }}>
      <div ref={panel} role="dialog" aria-modal="true" aria-label={label} tabIndex={-1} onKeyDown={trap} style={{ maxWidth: width }} className={clsx('mat-sheet sheet-in relative flex max-h-[calc(100vh-40px)] w-full flex-col overflow-hidden rounded-[24px] outline-none', className)} {...rest}>
        {closeButton && !locked && <IconButton label={t('win.close')} icon={X} size={30} onClick={onClose} className="absolute right-3.5 top-3.5 z-10 bg-line/[0.07]" />}
        {children}
      </div>
    </div>,
    document.body,
  )
}

/**
 * Fläche, die aus ihrem Auslöser wächst. Außerhalb klicken oder Esc schließt sie. `anchor` ist der Auslöser,
 * `align` die Kante, an der sie ausgerichtet wird. Findet sie unten keinen Platz, öffnet sie nach oben.
 */
export function Popover({ open, onClose, anchor, label, children, width = 260, align = 'end', className, role = 'dialog' }: { open: boolean; onClose: () => void; anchor: RefObject<HTMLElement | null>; label: string; children: ReactNode; width?: number; align?: 'start' | 'end'; className?: string; role?: 'dialog' | 'menu' }) {
  const { mounted, closing } = usePresence(open)
  const box = useRef<HTMLDivElement>(null)
  const [pos, setPos] = useState<{ left: number; top: number; origin: string; maxHeight: number } | null>(null)
  useEscape(() => { onClose(); anchor.current?.focus() }, open)
  useLayoutEffect(() => {
    if (!open) return
    const place = () => {
      const a = anchor.current, b = box.current
      if (!a || !b) return
      const k = rectScale(), v = viewSize(), r = a.getBoundingClientRect()
      const [l, t, rr, bt] = [r.left / k, r.top / k, r.right / k, r.bottom / k]
      const h = b.scrollHeight + 2
      const left = Math.max(10, Math.min(align === 'end' ? rr - width : l, v.width - width - 10))
      const up = bt + 8 + h > v.height - 10 && t > v.height - bt
      const top = up ? Math.max(10, t - 8 - h) : bt + 8
      const x = Math.max(0, Math.min(width, (l + rr) / 2 - left))
      setPos({ left, top, origin: `${x}px ${up ? '100%' : '0%'}`, maxHeight: up ? t - 18 : v.height - bt - 18 })
    }
    place()
    window.addEventListener('resize', place)
    const out = (e: PointerEvent) => { const n = e.target as Node; if (!box.current?.contains(n) && !anchor.current?.contains(n)) onClose() }
    window.addEventListener('pointerdown', out, true)
    return () => { window.removeEventListener('resize', place); window.removeEventListener('pointerdown', out, true) }
  }, [open, anchor, align, width, onClose])
  if (!mounted) return null
  return createPortal(
    <div ref={box} role={role} aria-label={label} data-popover style={{ width, left: pos?.left ?? 0, top: pos?.top ?? 0, transformOrigin: pos?.origin, maxHeight: pos?.maxHeight, visibility: pos ? undefined : 'hidden' }} className={clsx('mat-pop fixed z-[60] overflow-y-auto rounded-[18px]', closing ? 'pop-out' : 'pop-in', className)}>{children}</div>,
    document.body,
  )
}

/** Menü hinter einem Knopf („···“ oder „Mehr“). Pfeiltasten wandern, die Auswahl schließt es. */
export function Menu({ items, label, trigger, width = 220, align }: { items: { label: string; icon?: LucideIcon; onSelect: () => void; danger?: boolean; active?: boolean; disabled?: boolean }[]; label: string; trigger: (p: { ref: RefObject<HTMLButtonElement>; onClick: (e: React.MouseEvent) => void; 'aria-haspopup': 'menu'; 'aria-expanded': boolean; 'aria-label': string }) => ReactNode; width?: number; align?: 'start' | 'end' }) {
  const [open, setOpen] = useState(false)
  const ref = useRef<HTMLButtonElement>(null)
  const list = useRef<HTMLDivElement>(null)
  const close = useRef(() => setOpen(false)).current
  useEffect(() => { if (open) list.current?.querySelector<HTMLElement>('button:not(:disabled)')?.focus() }, [open])
  const key = (e: React.KeyboardEvent) => {
    const b = [...(list.current?.querySelectorAll<HTMLElement>('button:not(:disabled)') ?? [])]
    const i = b.indexOf(document.activeElement as HTMLElement)
    const go = e.key === 'ArrowDown' ? i + 1 : e.key === 'ArrowUp' ? i - 1 : e.key === 'Home' ? 0 : e.key === 'End' ? b.length - 1 : null
    if (go === null) return
    e.preventDefault()
    b[(go + b.length) % b.length]?.focus()
  }
  return (
    <>
      {trigger({ ref, onClick: (e) => { e.stopPropagation(); setOpen((o) => !o) }, 'aria-haspopup': 'menu', 'aria-expanded': open, 'aria-label': label })}
      <Popover open={open} onClose={close} anchor={ref} label={label} width={width} align={align} role="menu" className="p-1.5">
        <div ref={list} onKeyDown={key} onClick={(e) => e.stopPropagation()}>
          {items.map((m) => (
            <button key={m.label} type="button" role="menuitem" disabled={m.disabled} onClick={() => { setOpen(false); m.onSelect() }} className={clsx('flex h-9 w-full items-center gap-2.5 rounded-[11px] px-3 text-left text-[13px] outline-none hover:bg-line/[0.09] focus-visible:bg-line/[0.09] disabled:opacity-40', m.danger ? 'text-danger' : m.active ? 'font-semibold text-accent' : 'text-fg')}>
              {m.icon && <m.icon size={15} strokeWidth={1.9} className="shrink-0 opacity-80" />}{m.label}
            </button>
          ))}
        </div>
      </Popover>
    </>
  )
}

/**
 * Zahlenfeld, in dem man in Ruhe tippen kann: Übernommen wird erst beim Verlassen oder mit Enter, dann in den erlaubten Bereich gerückt.
 * Früher galt schon die „1“, während man „10“ tippte.
 */
export function NumberField({ value, min, max, onCommit, label, className, disabled }: { value: number; min: number; max: number; onCommit: (v: number) => void; label: string; className?: string; disabled?: boolean }) {
  const [draft, setDraft] = useState<string | null>(null)
  const commit = () => {
    if (draft === null) return
    const n = Math.round(Number(draft.replace(',', '.')))
    setDraft(null)
    if (draft.trim() === '' || !Number.isFinite(n)) return
    const v = Math.max(min, Math.min(max, n))
    if (v !== value) onCommit(v)
  }
  return <input type="text" inputMode="numeric" disabled={disabled} aria-label={label} title={`${min} – ${max}`} value={draft ?? String(value)} onChange={(e) => { if (/^\d*$/.test(e.target.value)) setDraft(e.target.value) }} onBlur={commit} onKeyDown={(e) => { if (e.key === 'Enter') commit(); else if (e.key === 'Escape' && draft !== null) { e.preventDefault(); e.stopPropagation(); setDraft(null) } }} className={clsx('field font-mono tabular-nums', className)} />
}
