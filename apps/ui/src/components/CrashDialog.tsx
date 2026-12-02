import { Bug, Copy } from 'lucide-react'
import { copyText } from '../lib/clipboard'
import { useEscape } from '../lib/useEscape'
import { useEffect, useState } from 'react'
import { Button } from './ui'
import { invoke } from '../lib/bridge'
import { useStore } from '../lib/store'

interface Report { when: string; version: string; platform: string; kind: string; text: string }

/** Nach einem Absturz: einmal erklären, was passiert ist, und einen Bericht zum Kopieren anbieten (ohne persönliche Daten). */
export function CrashDialog() {
  const [r, setR] = useState<Report | null>(null)
  useEffect(() => { invoke('app.crash.get').then(setR).catch(() => {}) }, [])
  const close = () => { void invoke('app.crash.clear').catch(() => {}); setR(null) }
  useEscape(close, !!r)
  if (!r) return null
  const body = `TRM-Craft ${r.version} (${r.platform})\n${r.when} – ${r.kind}\n\n${r.text}`
  return (
    <div className="fixed inset-0 z-[55] grid place-items-center bg-bg/70 p-6" data-crash-dialog>
      <div role="dialog" aria-modal="true" aria-label="TRM-Craft ist abgestürzt" className="glass flex max-h-[80vh] w-full max-w-lg flex-col rounded-card p-6">
        <span className="mb-3 grid h-10 w-10 place-items-center rounded-full bg-warn/15 text-warn"><Bug size={19} strokeWidth={1.75} /></span>
        <h2 className="font-display text-[19px] font-semibold">TRM-Craft hatte beim letzten Mal ein Problem</h2>
        <p className="mb-3 mt-1 text-[13px] text-muted">Deine Server und Welten sind nicht betroffen. Wenn das öfter passiert, kopiere den Bericht und schick ihn weiter – persönliche Pfade, IP-Adressen und Passwörter sind bereits entfernt.</p>
        <pre className="min-h-0 flex-1 select-text overflow-auto rounded-ctl bg-raised/60 p-3 font-mono text-[11.5px] leading-relaxed">{body}</pre>
        <div className="mt-4 flex justify-end gap-2">
          <Button variant="ghost" onClick={() => void copyText(body).then(() => useStore.getState().notify('Bericht kopiert.'))}><Copy size={14} strokeWidth={1.75} />Bericht kopieren</Button>
          <Button onClick={close}>Verstanden</Button>
        </div>
      </div>
    </div>
  )
}
