import { useEffect, useState } from 'react'
import { useT } from '../lib/i18n'
import { onAsk, type AskRequest } from '../lib/ask'
import { Button, Dialog } from './ui'

/** Zeigt die Fragen von `askText` und `askConfirm`, eine nach der anderen. Enter bestätigt, Esc bricht ab. */
export function AskDialog() {
  const t = useT()
  const [queue, setQueue] = useState<AskRequest[]>([])
  const [value, setValue] = useState('')
  const req = queue[0]
  useEffect(() => { onAsk((r) => setQueue((q) => [...q, r])); return () => onAsk(null) }, [])
  useEffect(() => { if (req?.kind === 'text') setValue(req.initial) }, [req])
  if (!req) return null
  const next = () => setQueue((q) => q.slice(1))
  const cancel = () => { if (req.kind === 'text') req.resolve(null); else req.resolve(false); next() }
  const ok = () => { if (req.kind === 'text') { const v = value.trim(); if (!v) return; req.resolve(v) } else req.resolve(true); next() }
  return (
    <Dialog key={queue.length} label={req.title} onClose={cancel} width={400} closeButton={false} data-ask-dialog={req.kind}>
      <form className="p-6" onSubmit={(e) => { e.preventDefault(); ok() }}>
        <h2 className="t-head">{req.title}</h2>
        {req.kind === 'text'
          ? <input data-autofocus value={value} onFocus={(e) => e.target.select()} onChange={(e) => setValue(e.target.value)} aria-label={req.label ?? req.title} maxLength={120} className="field mt-4 !h-10 w-full" />
          : req.body && <p className="mt-2 whitespace-pre-line text-[13.5px] leading-relaxed text-muted">{req.body}</p>}
        <div className="mt-6 flex justify-end gap-2">
          <Button variant="ghost" onClick={cancel} data-ask-cancel>{t('ui.cancel')}</Button>
          <Button type="submit" autoFocus={req.kind === 'confirm' && !req.danger} variant={req.kind === 'confirm' && req.danger ? 'danger' : 'primary'} disabled={req.kind === 'text' && !value.trim()} data-ask-confirm>{req.confirm ?? 'OK'}</Button>
        </div>
      </form>
    </Dialog>
  )
}
