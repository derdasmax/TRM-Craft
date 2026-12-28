/**
 * Das TRM-Craft-Zeichen als Vektor (assets/brand/TRMservices-Logos/statisch/TRM-Craft/svg/TRM-Craft.svg).
 * `id` hält die Verläufe auseinander, wenn das Zeichen mehrfach auf der Seite steht.
 */
export function Logo({ size, id, className }: { size: number; id: string; className?: string }) {
  const u = (n: string) => `url(#${id}-${n})`
  return (
    <svg width={size} height={size} viewBox="0 0 200 200" aria-hidden className={className} style={{ display: 'block' }}>
      <defs>
        <linearGradient id={`${id}-tile`} x1="0" y1="0" x2="0" y2="1"><stop offset="0" stopColor="#343C44" /><stop offset=".55" stopColor="#1A1F24" /><stop offset="1" stopColor="#0F1215" /></linearGradient>
        <linearGradient id={`${id}-sheen`} x1="0" y1="0" x2="0" y2="1"><stop offset="0" stopColor="#fff" stopOpacity=".16" /><stop offset=".45" stopColor="#fff" stopOpacity="0" /></linearGradient>
        <linearGradient id={`${id}-edge`} x1="0" y1="0" x2="0" y2="1"><stop offset="0" stopColor="#fff" stopOpacity=".22" /><stop offset=".3" stopColor="#fff" stopOpacity=".05" /><stop offset="1" stopColor="#fff" stopOpacity=".02" /></linearGradient>
        <linearGradient id={`${id}-r`} gradientUnits="userSpaceOnUse" x1="0" y1="70" x2="0" y2="160"><stop offset="0" stopColor="#86F2B6" /><stop offset="1" stopColor="#22B866" /></linearGradient>
        <linearGradient id={`${id}-t`} gradientUnits="userSpaceOnUse" x1="0" y1="40" x2="0" y2="160"><stop offset="0" stopColor="#fff" /><stop offset="1" stopColor="#C9D2DA" /></linearGradient>
        <mask id={`${id}-cut`} maskUnits="userSpaceOnUse" x="0" y="0" width="200" height="200"><rect width="200" height="200" fill="#fff" /><path d="M88 40V170" stroke="#000" strokeWidth="32" /></mask>
      </defs>
      <rect width="200" height="200" rx="46" fill={u('tile')} /><rect width="200" height="200" rx="46" fill={u('sheen')} />
      <rect x="1" y="1" width="198" height="198" rx="45" fill="none" stroke={u('edge')} strokeWidth="2" />
      <g transform="translate(100 100) scale(.78) translate(-96 -104)" fill="none" strokeWidth="20" strokeLinecap="round" strokeLinejoin="round">
        <g mask={u('cut')} stroke={u('r')}><path d="M88 84H120a22 22 0 0 1 0 44H88" /><path d="M112 128L144 156" /></g>
        <g stroke={u('t')}><path d="M48 52H128" /><path d="M88 52V152" /></g>
      </g>
    </svg>
  )
}
