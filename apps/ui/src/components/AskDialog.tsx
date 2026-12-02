import { useEffect, useRef, useState } from 'react'
import { Button } from './ui'
import { onAsk, type AskRequest } from '../lib/ask'
import { useEscape } from '../lib/useEscape'

/** Zeigt Eingabefragen von `askText`. Enter bestätigt, Esc bricht ab. */
export function AskDialog() {
  const [req, setReq] = useState<AskRequest | null>(null)
  const [value, setValue] = useState('')
  const input = useRef<HTMLInputElement>(null)
  useEffect(() => { onAsk((r) => { setReq(r); setValue(r.initial) }); return () => onAsk(null) }, [])
  useEffect(() => { if (req) requestAnimationFrame(() => { input.current?.focus(); input.current?.select() }) }, [req])
  const done = (v: string | null) => { req?.resolve(v); setReq(null) }
  useEscape(() => done(null), !!req)
  if (!req) return null
  return (
    <div className="overlay-in fixed inset-0 z-[58] grid place-items-center bg-bg/85 p-6" data-ask-dialog onMouseDown={(e) => e.target === e.currentTarget && done(null)}>
      <form role="dialog" aria-modal="true" aria-label={req.title} className="glass w-full max-w-sm rounded-card p-6" onSubmit={(e) => { e.preventDefault(); const v = value.trim(); if (v) done(v) }}>
        <h2 className="font-display text-[17px] font-semibold">{req.title}</h2>
        <input ref={input} value={value} onChange={(e) => setValue(e.target.value)} aria-label={req.label ?? req.title} maxLength={120} className="no-drag hairline mt-4 h-10 w-full select-text rounded-ctl bg-raised/60 px-3.5 text-[13.5px] outline-none focus:border-accent/50" />
        <div className="mt-5 flex justify-end gap-2">
          <Button type="button" variant="ghost" onClick={() => done(null)}>Abbrechen</Button>
          <Button type="submit" disabled={!value.trim()} data-ask-confirm>{req.confirm ?? 'OK'}</Button>
        </div>
      </form>
    </div>
  )
}
