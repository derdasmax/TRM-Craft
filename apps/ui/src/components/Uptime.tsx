import { useEffect, useState } from 'react'
import { useStore } from '../lib/store'

/** „3 h 12 min“, jede halbe Minute neu und nur, solange jemand hinsieht. */
export function Uptime({ since }: { since: number }) {
  const visible = useStore((s) => s.visible)
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => { if (!visible) return; setNow(Date.now()); const i = setInterval(() => setNow(Date.now()), 30_000); return () => clearInterval(i) }, [visible, since])
  const min = Math.max(0, Math.floor((now - since) / 60_000))
  const h = Math.floor(min / 60)
  return <span className="tabular-nums">{h >= 24 ? `${Math.floor(h / 24)} d ${h % 24} h` : h > 0 ? `${h} h ${min % 60} min` : `${min} min`}</span>
}
