import { useMemo } from 'react'

/** Farbiges Symbol aus dem Servernamen, solange kein eigenes Bild gesetzt ist. */
export function ServerIcon({ name, size = 44, src }: { name: string; size?: number; src?: string | null }) {
  const hue = useMemo(() => [...name].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7), [name])
  const radius = Math.round(size * 0.27)
  if (src) return <img src={src} alt="" width={size} height={size} className="shrink-0 object-cover" style={{ width: size, height: size, borderRadius: radius, imageRendering: 'pixelated' }} />
  return (
    <span className="grid shrink-0 place-items-center font-bold text-white shadow-[inset_0_1px_0_rgb(255_255_255/0.22)]" style={{ width: size, height: size, borderRadius: radius, fontSize: Math.round(size * 0.42), background: `linear-gradient(160deg, hsl(${hue} 42% 46%), hsl(${(hue + 24) % 360} 44% 27%))` }} aria-hidden>
      {name.trim().slice(0, 1).toUpperCase() || 'S'}
    </span>
  )
}
