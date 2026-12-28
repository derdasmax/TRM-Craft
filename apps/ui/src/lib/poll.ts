import { useEffect, useRef } from 'react'
import { useStore } from './store'

/** Ruft `fn` sofort und danach alle `ms` auf, aber nur solange das Fenster zu sehen ist. Eine langsame Antwort wird abgewartet, nie überholt. */
export function usePoll(fn: () => Promise<unknown>, ms: number, on = true, key = ''): void {
  const visible = useStore((s) => s.visible)
  const f = useRef(fn)
  f.current = fn
  useEffect(() => {
    if (!on || !visible) return
    let stop = false
    let timer: ReturnType<typeof setTimeout> | undefined
    const tick = () => { void Promise.resolve().then(() => f.current()).catch(() => {}).finally(() => { if (!stop) timer = setTimeout(tick, ms) }) }
    tick()
    return () => { stop = true; clearTimeout(timer) }
  }, [ms, on, visible, key])
}
