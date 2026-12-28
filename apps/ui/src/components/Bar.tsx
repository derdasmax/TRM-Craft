/** Fortschrittsbalken. `null`: Es läuft etwas, aber ohne Prozentzahl. */
export function Bar({ value, label }: { value: number | null; label: string }) {
  return (
    <div className="h-1.5 overflow-hidden rounded-full bg-line/10" role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={value === null ? undefined : Math.round(value)}>
      {value === null ? <div className="indeterminate h-full w-2/5 rounded-full bg-accent" /> : <div className="h-full w-full origin-left rounded-full bg-accent transition-transform duration-500 ease-spring" style={{ transform: `scaleX(${Math.max(0, Math.min(100, value)) / 100})` }} />}
    </div>
  )
}
