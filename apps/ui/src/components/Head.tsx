import { useState } from 'react'

const SKIN_OK = /^\w{3,16}$/

/** Skin-Kopf eines Spielers. Bedrock-Namen (Punkt, Leerzeichen) und Köpfe, die nicht laden, bekommen einen Buchstaben. */
export function Head({ name, size = 32 }: { name: string; size?: number }) {
  const [bad, setBad] = useState(false)
  const box = { width: size, height: size, borderRadius: Math.round(size * 0.24) }
  if (bad || !SKIN_OK.test(name)) return <span style={{ ...box, fontSize: Math.round(size * 0.4) }} className="grid shrink-0 place-items-center bg-raised font-bold text-dim" aria-hidden>{name.replace(/^\./, '')[0]?.toUpperCase() ?? '?'}</span>
  return <img src={`https://mc-heads.net/avatar/${name}/${size * 2}`} onError={() => setBad(true)} alt="" width={size} height={size} loading="lazy" draggable={false} style={box} className="shrink-0 bg-raised [image-rendering:pixelated]" />
}
