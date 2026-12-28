import type { ServerView } from '@trm/core'
import { useStore } from './store'

export const byAge = (servers: Record<string, ServerView>) => Object.values(servers).sort((a, b) => a.createdAt.localeCompare(b.createdAt))
let last: string[] = []
/** Kennungen aller Server, älteste zuerst. Die Liste bleibt dieselbe, solange keiner dazukommt oder geht. */
export function useServerIds(): string[] {
  return useStore((s) => {
    const next = byAge(s.servers).map((x) => x.id)
    if (next.length !== last.length || next.some((x, i) => x !== last[i])) last = next
    return last
  })
}
