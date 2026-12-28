import { useEffect, useState } from 'react'
import type { SecretName } from '@trm/core'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useDuo } from '../lib/duo'
import { Button } from './ui'

/** Ein Geheimnis: Es geht nur hinein, nie wieder heraus. Gespeichert liegt es im Schlüsselbund des Systems. */
export function SecretField({ name, label, placeholder, onChange }: { name: SecretName; label: string; placeholder?: string; onChange?: (has: boolean) => void }) {
  const l = useDuo()
  const [has, setHas] = useState(false)
  const [value, setValue] = useState('')
  useEffect(() => { invoke('secrets.has', name).then(setHas).catch(() => {}) }, [name])
  const put = async () => { if (await act(async () => { await invoke('secrets.set', { name, value: value.trim() }); return true })) { setValue(''); setHas(true); onChange?.(true) } }
  const drop = async () => { if (await act(async () => { await invoke('secrets.delete', name); return true })) { setHas(false); onChange?.(false) } }
  if (has) return <div className="flex items-center gap-2"><span className="text-[12.5px] text-accent">{l('Gespeichert', 'Saved')}</span><Button variant="ghost" onClick={() => void drop()}>{l('Entfernen', 'Remove')}</Button></div>
  return (
    <form className="flex min-w-0 items-center gap-2" onSubmit={(e) => { e.preventDefault(); if (value.trim()) void put() }}>
      <input type="password" autoComplete="off" value={value} onChange={(e) => setValue(e.target.value)} aria-label={label} placeholder={placeholder ?? l('Nicht gesetzt', 'Not set')} className="field w-56 min-w-0" />
      <Button type="submit" disabled={!value.trim()}>{l('Speichern', 'Save')}</Button>
    </form>
  )
}
