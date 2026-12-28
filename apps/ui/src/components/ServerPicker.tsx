import { useMemo } from 'react'
import type { ServerView } from '@trm/core'
import { useT } from '../lib/i18n'
import { byAge } from '../lib/servers'
import { useStore } from '../lib/store'

/** Server, um den es auf einer allgemeinen Seite (Netzwerk, Mods, Sicherheit) geht. Merkt sich die Wahl app-weit. */
export function usePickedServer(ok?: (s: ServerView) => boolean): { server: ServerView | undefined; list: ServerView[] } {
  const servers = useStore((s) => s.servers)
  const selected = useStore((s) => s.selected)
  return useMemo(() => {
    const list = byAge(servers).filter((s) => !ok || ok(s))
    return { list, server: list.find((s) => s.id === selected) ?? list[0] }
  }, [servers, selected, ok])
}

export function ServerPicker({ value, list }: { value: string; list: ServerView[] }) {
  const t = useT()
  if (list.length < 2) return null
  return (
    <select value={value} onChange={(e) => useStore.setState({ selected: e.target.value })} className="field max-w-[240px]" aria-label={t('srv.pick')} data-server-picker>
      {list.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
    </select>
  )
}
