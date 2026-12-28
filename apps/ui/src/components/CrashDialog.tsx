import { Bug, Copy } from 'lucide-react'
import { useEffect, useState } from 'react'
import { invoke } from '../lib/bridge'
import { copyText } from '../lib/clipboard'
import { useStore } from '../lib/store'
import { Button, Dialog } from './ui'

interface Report { when: string; version: string; platform: string; kind: string; text: string }

/** Nach einem Absturz: einmal erklären, was passiert ist, und einen Bericht zum Kopieren anbieten (ohne persönliche Daten). */
export function CrashDialog() {
  const [r, setR] = useState<Report | null>(null)
  useEffect(() => { invoke('app.crash.get').then(setR).catch(() => {}) }, [])
  if (!r) return null
  const close = () => { void invoke('app.crash.clear').catch(() => {}); setR(null) }
  const notify = useStore.getState().notify
  const body = `TRM-Craft ${r.version} (${r.platform})\n${r.when} – ${r.kind}\n\n${r.text}`
  return (
    <Dialog label="TRM-Craft ist abgestürzt" onClose={close} width={520} data-crash-dialog="">
      <div className="px-7 pt-7"><Bug size={26} strokeWidth={1.7} className="text-warn" /><h2 className="mt-3 text-[21px] font-bold leading-tight tracking-[-0.02em]">TRM-Craft hatte beim letzten Mal ein Problem</h2>
        <p className="mb-4 mt-1.5 text-[13.5px] leading-relaxed text-muted">Deine Server und Welten sind nicht betroffen. Wenn das öfter passiert, kopiere den Bericht und schick ihn weiter. Persönliche Pfade, IP-Adressen und Passwörter sind bereits entfernt.</p></div>
      <pre className="well mx-7 min-h-0 flex-1 select-text overflow-auto p-3.5 font-mono text-[11.5px] leading-relaxed text-dim">{body}</pre>
      <div className="flex justify-end gap-2 px-7 py-5">
        <Button variant="ghost" onClick={() => void copyText(body).then(() => notify('Bericht kopiert.'), () => notify('Kopieren nicht möglich.'))}><Copy size={14} strokeWidth={1.9} />Bericht kopieren</Button>
        <Button data-autofocus onClick={close}>Verstanden</Button>
      </div>
    </Dialog>
  )
}
